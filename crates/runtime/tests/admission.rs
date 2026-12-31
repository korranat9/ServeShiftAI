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
