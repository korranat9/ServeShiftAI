use registry::{Catalog, Profiles, Service, Store};
use serveshiftai_runtime::{Failure, Scheduler, State};
use tokio::time::{Duration, sleep};

fn spec(id: &str, priority: u8) -> Service {
    let demo: Catalog = serde_json::from_str(include_str!("../../../examples/demo.json")).unwrap();
    Service {
        id: id.into(),
        priority,
        aliases: vec![id.into()],
        concurrency: 1,
        ..demo.services[0].clone()
    }
}
fn open(services: Vec<Service>, capacity: u16, max_queue: usize) -> (Scheduler, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(&dir.path().join("registry.sqlite")).unwrap();
    let scheduler = Scheduler::open(
        db,
        Profiles::new(),
        capacity,
        8484,
        max_queue,
        reqwest::Client::new(),
    )
    .unwrap();
    scheduler
        .update(Catalog {
            revision: 0,
            services,
            ..Default::default()
        })
        .unwrap();
    (scheduler, dir)
}
async fn tick() {
    sleep(Duration::from_millis(40)).await;
}

#[tokio::test(start_paused = true)]
async fn one_launch_for_two_waiters_and_warm_reuse() {
    let mut model = spec("chat", 2);
    model.concurrency = 2;
    model.idle_ms = 150;
    let (s, _dir) = open(vec![model], 1, 8);
    let (a, b) = tokio::join!(s.acquire("chat"), s.acquire("chat"));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(s.snapshot().services[0].active, 2);
    assert_eq!(s.drain("chat"), Err(Failure::Conflict));
    drop((a, b));
    let c = s.acquire("chat").await.unwrap();
    assert_eq!(s.snapshot().services[0].starts, 1);
    sleep(Duration::from_secs(1)).await;
    assert_eq!(s.snapshot().reserved, 1);
    drop(c);
    for _ in 0..8 {
        tick().await
    }
    assert_eq!(s.snapshot().reserved, 0);
    assert_eq!(s.snapshot().services[0].state, State::Cold);
}

#[tokio::test(start_paused = true)]
async fn bounded_queue_cancels_and_times_out() {
    let mut model = spec("chat", 2);
    model.queue_ms = 500;
    let (s, _dir) = open(vec![model], 1, 1);
    let _running = s.acquire("chat").await.unwrap();
    let clone = s.clone();
    let waiting = tokio::spawn(async move { clone.acquire("chat").await });
    tick().await;
    assert!(matches!(s.acquire("chat").await, Err(Failure::Full)));
    waiting.abort();
    tick().await;
    tick().await;
    assert!(s.snapshot().queue.is_empty());
    assert!(matches!(s.acquire("chat").await, Err(Failure::Expired)));
    assert_eq!(s.snapshot().services[0].active, 1);
}

#[tokio::test(start_paused = true)]
async fn priority_and_aging_are_global() {
    for (delay, first) in [(0, "chat"), (8100, "batch")] {
        let (s, _dir) = open(
            vec![spec("held", 1), spec("batch", 0), spec("chat", 3)],
            1,
            5,
        );
        let held = s.acquire("held").await.unwrap();
        let clone = s.clone();
        let batch = tokio::spawn(async move { clone.acquire("batch").await.unwrap() });
        tick().await;
        sleep(Duration::from_millis(delay)).await;
        let clone = s.clone();
        let chat = tokio::spawn(async move { clone.acquire("chat").await.unwrap() });
        tick().await;
        assert_eq!(s.snapshot().queue[0].service, first);
        drop(held);
        for _ in 0..10 {
            tick().await
        }
        assert_eq!(batch.is_finished(), first == "batch");
        assert_eq!(chat.is_finished(), first == "chat");
        drop(if first == "batch" {
            batch.await.unwrap()
        } else {
            chat.await.unwrap()
        });
    }
}

#[tokio::test(start_paused = true)]
async fn multi_slot_request_never_starts_partially() {
    let mut pair = spec("pair", 3);
    pair.slots = 2;
    let (s, _dir) = open(vec![spec("held", 1), pair], 2, 4);
    let held = s.acquire("held").await.unwrap();
    let other = s.clone();
    let pair = tokio::spawn(async move { other.acquire("pair").await.unwrap() });
    tick().await;
    assert_eq!(s.snapshot().reserved, 1);
    assert_eq!(s.snapshot().services[1].starts, 0);
    drop(held);
    let _pair = pair.await.unwrap();
    assert_eq!(s.snapshot().reserved, 2);
}

#[tokio::test(start_paused = true)]
async fn failed_start_releases_capacity_and_edit_allows_recovery() {
    let mut model = spec("bad", 1);
    model.startup_ms = 10;
    let (s, _dir) = open(vec![model], 1, 4);
    assert!(matches!(s.acquire("bad").await, Err(Failure::Startup)));
    assert_eq!(s.snapshot().reserved, 0);
    let mut c = s.snapshot().catalog;
    c.services[0].startup_ms = 400;
    s.update(c.clone()).unwrap();
    assert_eq!(s.update(c), Err(Failure::Conflict));
    let _lease = s.acquire("bad").await.unwrap();
    let mut c = s.snapshot().catalog;
    c.services.clear();
    assert_eq!(s.update(c), Err(Failure::Conflict));
    s.close();
    assert!(matches!(s.acquire("bad").await, Err(Failure::Shutdown)));
}

#[tokio::test(start_paused = true)]
async fn dropping_one_waiter_does_not_cancel_a_shared_launch() {
    let (s, _dir) = open(vec![spec("shared", 1)], 1, 5);
    let a = s.clone();
    let abandoned = tokio::spawn(async move { a.acquire("shared").await });
    tick().await;
    assert_eq!(s.snapshot().services[0].state, State::Starting);
    abandoned.abort();
    let live = s.acquire("shared").await.unwrap();
    assert_eq!(s.snapshot().services[0].starts, 1);
    assert_eq!(s.snapshot().services[0].active, 1);
    drop(live);
    s.shutdown().await;
    assert_eq!(s.snapshot().reserved, 0);
}

#[tokio::test(start_paused = true)]
async fn capacity_pressure_reclaims_only_the_needed_idle_slots() {
    let (s, _dir) = open(vec![spec("a", 1), spec("b", 1), spec("c", 1)], 2, 5);
    let (a, b) = tokio::join!(s.acquire("a"), s.acquire("b"));
    drop(a.unwrap());
    tick().await;
    drop(b.unwrap());
    tick().await;
    let _c = s.acquire("c").await.unwrap();
    assert_eq!(s.snapshot().services[0].state, State::Cold);
    assert_eq!(s.snapshot().services[1].state, State::Ready);
    assert_eq!(s.snapshot().reserved, 2);
}

fn gpu(id: &str, devices: &[&str], count: u8, mb: u32) -> Service {
    let mut job = spec(id, 2);
    let r = &mut job.resources;
    r.gpu_count = count;
    r.gpu_ids = devices.iter().map(|id| id.to_string()).collect();
    r.vram_mib = mb;
    job
}

#[tokio::test(start_paused = true)]
async fn share_only_when_every_resource_fits() {
    let mut first = gpu("first", &[], 1, 4096);
    first.resources.cpu_threads = 7;
    first.resources.ram_mib = 32000;
    let mut cpu = spec("cpu", 2);
    cpu.resources.cpu_threads = 6;
    let mut ram = spec("ram", 2);
    ram.resources.ram_mib = 18000;
    let mut exclusive = gpu("exclusive", &["gpu-a"], 1, 512);
    exclusive.resources.exclusive = true;
    let (s, _dir) = open(
        vec![
            first,
            gpu("second", &[], 1, 4096),
            gpu("both", &[], 2, 8192),
            cpu,
            ram,
            exclusive,
        ],
        6,
        8,
    );
    s.control("first", "start").unwrap();
    s.control("second", "start").unwrap();
    let snap = s.snapshot();
    assert_eq!(snap.free.gpus["gpu-a"], 6144);
    assert_eq!(snap.free.gpus["gpu-b"], 14336);
    assert_eq!(snap.free.cpu_threads, 5);
    assert_eq!(snap.free.ram_mib, 17152);
    for blocked in ["cpu", "ram", "both", "exclusive"] {
        assert_eq!(s.control(blocked, "start"), Err(Failure::Conflict));
    }
    assert_eq!(s.snapshot().reserved, 2);
    s.control("second", "stop").unwrap();
    for _ in 0..6 {
        tick().await;
    }
    s.control("both", "start").unwrap();
    let snap = s.snapshot();
    assert_eq!(
        snap.services
            .iter()
            .find(|x| x.id == "both")
            .unwrap()
            .devices,
        ["gpu-a", "gpu-b"]
    );
    assert_eq!(snap.free.gpus["gpu-a"], 2048);
    assert_eq!(snap.free.gpus["gpu-b"], 6144);
}

#[tokio::test(start_paused = true)]
async fn contention_reclaims_only_the_needed_device() {
    let (s, _dir) = open(
        vec![
            gpu("a", &["gpu-a"], 1, 12000),
            gpu("b", &["gpu-b"], 1, 12000),
            gpu("c", &["gpu-b"], 1, 8000),
        ],
        3,
        8,
    );
    drop(s.acquire("a").await.unwrap());
    drop(s.acquire("b").await.unwrap());
    let active = s.acquire("c").await.unwrap();
    let snap = s.snapshot();
    assert_eq!(snap.services[0].state, State::Ready);
    assert_eq!(snap.services[1].state, State::Cold);
    assert_eq!(snap.services[2].devices, ["gpu-b"]);
    s.control("c", "stop").unwrap();
    assert!(matches!(s.acquire("c").await, Err(Failure::Unknown)));
    tick().await;
    assert_eq!(s.snapshot().services[2].active, 1);
    drop(active);
    for _ in 0..5 {
        tick().await;
    }
    assert_eq!(s.snapshot().reserved, 1);
    assert_eq!(s.snapshot().services[0].starts, 1);
}

#[tokio::test(start_paused = true)]
async fn live_mode_requires_fresh_data_and_valid_affinity() {
    let (s, _dir) = open(vec![gpu("job", &[], 2, 1024)], 2, 8);
    let mut c = s.snapshot().catalog;
    c.services[0].resources.gpu_ids = vec!["gpu-a".into()];
    assert_eq!(s.update(c), Err(Failure::Invalid));
    let mut c = s.snapshot().catalog;
    c.budget.live = true;
    s.update(c).unwrap();
    assert_eq!(s.control("job", "start"), Err(Failure::Conflict));
    assert_eq!(s.snapshot().reserved, 0);
    assert_eq!(s.snapshot().free.gpus["gpu-a"], 0);
}

fn worker(id: &str, device: &str, preemptible: bool) -> Service {
    let mut job = gpu(id, &[device], 1, 512);
    job.resources.exclusive = true;
    job.aliases.clear();
    job.model.clear();
    job.idle = Some(registry::IdlePolicy {
        delay_ms: 200,
        preemptible,
        whole_host: false,
        restart_ms: 0,
        thermal: None,
    });
    job
}

async fn settle() {
    for _ in 0..12 {
        tick().await;
    }
}

#[tokio::test(start_paused = true)]
async fn worker_yields_then_resumes_without_touching_another_card() {
    let mut llm = gpu("llm", &["gpu-a"], 1, 8192);
    llm.idle_ms = 120;
    let (s, _dir) = open(
        vec![worker("a", "gpu-a", true), worker("b", "gpu-b", true), llm],
        2,
        6,
    );
    tick().await;
    assert_eq!(s.snapshot().reserved, 0);
    settle().await;
    assert_eq!(s.snapshot().reserved, 2);
    let lease = s.acquire("llm").await.unwrap();
    let snap = s.snapshot();
    assert_eq!(snap.services[0].state, State::Cold);
    assert_eq!(snap.services[1].state, State::Ready);
    assert_eq!(snap.services[2].devices, ["gpu-a"]);
    settle().await;
    assert_eq!(s.snapshot().services[0].starts, 1);
    drop(lease);
    for _ in 0..6 {
        tick().await;
    }
    assert_eq!(s.snapshot().services[0].starts, 1);
    settle().await;
    let snap = s.snapshot();
    assert_eq!(snap.services[0].starts, 2);
    assert_eq!(snap.services[1].starts, 1);
    assert_eq!(snap.services[2].state, State::Cold);
    s.control("a", "stop").unwrap();
    settle().await;
    assert_eq!(s.snapshot().reserved, 1);
    assert_eq!(s.control("a", "start"), Err(Failure::Invalid));
    s.control("a", "auto").unwrap();
    settle().await;
    assert_eq!(s.snapshot().reserved, 2);
}

#[tokio::test(start_paused = true)]
async fn protected_worker_prevents_partial_multi_gpu_eviction() {
    let mut llm = gpu("llm", &[], 2, 2048);
    llm.queue_ms = 600;
    let (s, _dir) = open(
        vec![worker("a", "gpu-a", true), worker("b", "gpu-b", false), llm],
        2,
        4,
    );
    settle().await;
    assert!(matches!(s.acquire("llm").await, Err(Failure::Expired)));
    assert_eq!(s.snapshot().reserved, 2);
    assert_eq!(s.snapshot().services[0].starts, 1);
    s.control("b", "stop").unwrap();
    let _lease = s.acquire("llm").await.unwrap();
    assert_eq!(s.snapshot().services[2].devices.len(), 2);
    assert_eq!(s.snapshot().reserved, 1);
}

#[tokio::test(start_paused = true)]
async fn whole_host_grace_resets_and_stays_off_until_enabled() {
    let mut a = worker("a", "gpu-a", true);
    a.idle.as_mut().unwrap().whole_host = true;
    a.enabled = false;
    let (s, _dir) = open(vec![a, gpu("other", &["gpu-b"], 1, 2048)], 2, 4);
    settle().await;
    assert_eq!(s.snapshot().reserved, 0);
    s.control("a", "auto").unwrap();
    tick().await;
    let lease = s.acquire("other").await.unwrap();
    settle().await;
    assert_eq!(s.snapshot().services[0].starts, 0);
    drop(lease);
    tick().await;
    s.drain("other").unwrap();
    settle().await;
    assert_eq!(s.snapshot().services[0].state, State::Ready);
    let _lease = s.acquire("other").await.unwrap();
    assert_eq!(s.snapshot().services[0].state, State::Cold);
}

#[tokio::test(start_paused = true)]
async fn operator_start_yields_idle_and_stays_pinned() {
    let (s, _dir) = open(
        vec![
            worker("grid", "gpu-a", true),
            gpu("model", &["gpu-a"], 1, 4096),
        ],
        1,
        4,
    );
    settle().await;
    assert_eq!(s.snapshot().services[0].state, State::Ready);
    s.control("model", "start").unwrap();
    settle().await;
    assert_eq!(s.snapshot().services[0].state, State::Cold);
    assert_eq!(s.snapshot().services[1].state, State::Ready);
    assert!(s.snapshot().services[1].pinned);
    s.control("model", "stop").unwrap();
    settle().await;
    assert_eq!(s.snapshot().services[0].starts, 2);
}
