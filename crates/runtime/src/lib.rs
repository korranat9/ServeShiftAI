//! Single-host scheduler. Only the coordinator mutates service state.
//! Lifecycle tasks never hold the admission lock during network or process I/O.
mod lifecycle;
use lifecycle::Instance;
use registry::{Catalog, Profiles, Service, Store};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unknown,
    Full,
    Expired,
    Shutdown,
    Startup,
    Conflict,
    Invalid,
    Storage,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Cold,
    Starting,
    Ready,
    Draining,
    Error,
}

#[derive(Serialize)]
pub struct Status {
    pub id: String,
    pub state: State,
    pub active: u16,
    pub starts: u64,
    pub error: Option<&'static str>,
}
#[derive(Serialize)]
pub struct Waiting {
    pub service: String,
    pub wait_ms: u64,
    pub reason: &'static str,
}
#[derive(Serialize)]
pub struct Snapshot {
    pub catalog: Catalog,
    pub capacity: u16,
    pub reserved: u16,
    pub services: Vec<Status>,
    pub queue: Vec<Waiting>,
}

struct Entry {
    spec: Service,
    state: State,
    active: u16,
    idle_since: Instant,
    instance: Option<Instance>,
    starts: u64,
    error: Option<&'static str>,
    fresh: bool,
    cancel: Option<oneshot::Sender<()>>,
}
impl Entry {
    fn new(spec: Service) -> Self {
        Self {
            spec,
            state: State::Cold,
            active: 0,
            idle_since: Instant::now(),
            instance: None,
            starts: 0,
            error: None,
            fresh: false,
            cancel: None,
        }
    }
    fn active(&self) -> u16 {
        self.active
    }
    fn reserved(&self) -> bool {
        matches!(self.state, State::Starting | State::Ready | State::Draining)
            || self.active > 0
            || self.error == Some("stop_failed")
    }
}
struct Ticket {
    id: String,
    since: Instant,
    reply: oneshot::Sender<Result<Lease, Failure>>,
}
pub struct Lease {
    pub service: Service,
    release: mpsc::UnboundedSender<Event>,
    notify: Arc<Notify>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.release.send(Event::Released(self.service.id.clone()));
        self.notify.notify_one();
    }
}

enum Event {
    Started(String, Result<Instance, &'static str>),
    Stopped(String, bool),
    Released(String),
}
struct Inner {
    catalog: Catalog,
    capacity: u16,
    profiles: Profiles,
    listen: u16,
    store: Store,
    entries: BTreeMap<String, Entry>,
    queue: Vec<Ticket>,
    max_queue: usize,
    tx: mpsc::UnboundedSender<Event>,
    rx: mpsc::UnboundedReceiver<Event>,
    client: reqwest::Client,
    closing: bool,
}
#[derive(Clone)]
pub struct Scheduler {
    inner: Arc<Mutex<Inner>>,
    notify: Arc<Notify>,
}

impl Scheduler {
    pub fn open(
        store: Store,
        profiles: Profiles,
        capacity: u16,
        listen: u16,
        max_queue: usize,
        client: reqwest::Client,
    ) -> anyhow::Result<Self> {
        let catalog = store.load()?;
        registry::validate(&catalog.services, &profiles, capacity, listen)?;
        let entries = catalog
            .services
            .iter()
            .map(|s| (s.id.clone(), Entry::new(s.clone())))
            .collect();
        let (tx, rx) = mpsc::unbounded_channel();
        let inner = Arc::new(Mutex::new(Inner {
            catalog,
            profiles,
            capacity,
            listen,
            store,
            entries,
            max_queue,
            queue: vec![],
            tx,
            rx,
            client,
            closing: false,
        }));
        let notify = Arc::new(Notify::new());
        let weak = Arc::downgrade(&inner);
        let wake = notify.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {_=wake.notified()=>{},_=tokio::time::sleep(Duration::from_millis(25))=>{}}
                let Some(shared) = weak.upgrade() else { break };
                shared.lock().expect("scheduler").step(&wake);
            }
        });
        Ok(Self { inner, notify })
    }
    pub fn snapshot(&self) -> Snapshot {
        let a = self.inner.lock().expect("scheduler");
        Snapshot {
            catalog: a.catalog.clone(),
            capacity: a.capacity,
            reserved: a.reserved(),
            services: a
                .entries
                .values()
                .map(|e| Status {
                    id: e.spec.id.clone(),
                    state: e.state,
                    active: e.active(),
                    starts: e.starts,
                    error: e.error,
                })
                .collect(),
            queue: a
                .queue
                .iter()
                .map(|t| Waiting {
                    service: t.id.clone(),
                    wait_ms: t.since.elapsed().as_millis() as u64,
                    reason: match a.entries[&t.id].state {
                        State::Starting => "starting",
                        State::Ready => "concurrency",
                        State::Draining => "draining",
                        _ => "capacity",
                    },
                })
                .collect(),
        }
    }
    pub fn update(&self, mut next: Catalog) -> Result<u64, Failure> {
        let mut a = self.inner.lock().expect("scheduler");
        if a.closing {
            return Err(Failure::Shutdown);
        }
        if next.revision != a.catalog.revision {
            return Err(Failure::Conflict);
        }
        registry::validate(&next.services, &a.profiles, a.capacity, a.listen)
            .map_err(|_| Failure::Invalid)?;
        for (id, e) in &a.entries {
            if (e.reserved() || a.queue.iter().any(|t| t.id == *id))
                && !next.services.contains(&e.spec)
            {
                return Err(Failure::Conflict);
            }
        }
        next.revision = a
            .store
            .save(&next, &a.profiles, a.capacity, a.listen)
            .map_err(|_| Failure::Storage)?;
        a.entries.retain(|_, e| next.services.contains(&e.spec));
        for s in &next.services {
            a.entries
                .entry(s.id.clone())
                .or_insert_with(|| Entry::new(s.clone()));
        }
        a.catalog = next;
        Ok(a.catalog.revision)
    }
    pub async fn acquire(&self, alias: &str) -> Result<Lease, Failure> {
        let (reply, rx) = oneshot::channel();
        {
            let mut a = self.inner.lock().expect("scheduler");
            if a.closing {
                return Err(Failure::Shutdown);
            }
            let s = a
                .catalog
                .services
                .iter()
                .find(|s| s.enabled && s.aliases.iter().any(|v| v == alias))
                .ok_or(Failure::Unknown)?;
            let id = s.id.clone();
            if a.queue.len() >= a.max_queue {
                return Err(Failure::Full);
            }
            a.queue.push(Ticket {
                id,
                since: Instant::now(),
                reply,
            });
        }
        self.notify.notify_one();
        rx.await.unwrap_or(Err(Failure::Shutdown))
    }
    pub fn drain(&self, id: &str) -> Result<(), Failure> {
        let mut a = self.inner.lock().expect("scheduler");
        let e = a.entries.get(id).ok_or(Failure::Unknown)?;
        if e.active() > 0 || e.state != State::Ready || a.queue.iter().any(|t| t.id == id) {
            return Err(Failure::Conflict);
        }
        a.stop(id);
        Ok(())
    }
    pub fn close(&self) {
        let mut a = self.inner.lock().expect("scheduler");
        a.closing = true;
        for t in a.queue.drain(..) {
            let _ = t.reply.send(Err(Failure::Shutdown));
        }
        self.notify.notify_one();
    }
    pub async fn shutdown(&self) {
        self.close();
        while self
            .snapshot()
            .services
            .iter()
            .any(|s| matches!(s.state, State::Starting | State::Draining | State::Ready))
        {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

impl Inner {
    fn reserved(&self) -> u16 {
        self.entries
            .values()
            .filter(|e| e.reserved())
            .map(|e| e.spec.slots)
            .sum()
    }
    fn stop(&mut self, id: &str) {
        let e = self.entries.get_mut(id).expect("registered");
        let Some(child) = e.instance.take() else {
            return;
        };
        e.state = State::Draining;
        let ms = e.spec.stop_ms;
        let tx = self.tx.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let _ = tx.send(Event::Stopped(id, child.stop(ms).await));
        });
    }
    fn start(&mut self, id: &str) {
        let e = self.entries.get_mut(id).expect("registered");
        e.state = State::Starting;
        let (cancel, rx) = oneshot::channel();
        e.cancel = Some(cancel);
        e.starts += 1;
        e.error = None;
        let tx = self.tx.clone();
        let profile = self.profiles.get(id).cloned();
        let s = e.spec.clone();
        let client = self.client.clone();
        tokio::spawn(async move {
            let result = lifecycle::launch(&s, profile, &client, rx).await;
            let _ = tx.send(Event::Started(s.id, result));
        });
    }
    fn events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Released(id) => {
                    let e = self.entries.get_mut(&id).expect("leased");
                    e.active -= 1;
                    e.idle_since = Instant::now();
                }
                Event::Stopped(id, ok) => {
                    let e = self.entries.get_mut(&id).expect("draining");
                    e.state = if ok { State::Cold } else { State::Error };
                    e.error = (!ok).then_some("stop_failed");
                }
                Event::Started(id, result) => {
                    let e = self.entries.get_mut(&id).expect("starting");
                    e.cancel = None;
                    match result {
                        Err("cancelled") => {
                            e.state = State::Cold;
                        }
                        Ok(child) => {
                            e.state = State::Ready;
                            e.instance = Some(child);
                            e.fresh = true;
                            e.idle_since = Instant::now();
                        }
                        Err(code) => {
                            e.state = State::Error;
                            e.error = Some(code);
                            let mut pending = Vec::new();
                            for t in self.queue.drain(..) {
                                if t.id == id {
                                    let _ = t.reply.send(Err(Failure::Startup));
                                } else {
                                    pending.push(t);
                                }
                            }
                            self.queue = pending;
                        }
                    }
                }
            }
        }
    }
    fn step(&mut self, notify: &Arc<Notify>) {
        self.events();
        let now = Instant::now();
        for e in self.entries.values_mut() {
            if e.instance.as_mut().is_some_and(Instance::exited) {
                e.instance = None;
                e.error = Some("child_exited");
                e.state = State::Error;
            }
        }
        let mut pending = Vec::new();
        for t in self.queue.drain(..) {
            if t.reply.is_closed() {
                continue;
            }
            let spec = &self.entries[&t.id].spec;
            if now.duration_since(t.since) >= Duration::from_millis(spec.queue_ms) {
                let _ = t.reply.send(Err(Failure::Expired));
            } else {
                pending.push(t);
            }
        }
        // Each 2s of waiting earns one priority level. Preserve FIFO on ties.
        pending.sort_by_key(|t| {
            let age = now.duration_since(t.since).as_millis() / 2000;
            (
                std::cmp::Reverse(u128::from(self.entries[&t.id].spec.priority) + age),
                t.since,
            )
        });
        let mut pressure = 0;
        for t in pending {
            let e = &self.entries[&t.id];
            if e.error == Some("stop_failed") {
                let _ = t.reply.send(Err(Failure::Startup));
                continue;
            }
            if e.state == State::Ready
                && e.active() < e.spec.concurrency
                && (pressure == 0 || e.fresh)
            {
                let lease = Lease {
                    service: e.spec.clone(),
                    release: self.tx.clone(),
                    notify: notify.clone(),
                };
                let _ = t.reply.send(Ok(lease));
                let e = self.entries.get_mut(&t.id).unwrap();
                e.active += 1;
                e.fresh = false;
                continue;
            }
            if matches!(e.state, State::Cold | State::Error) && e.active() == 0 && pressure == 0 {
                if e.spec.slots <= self.capacity - self.reserved() {
                    self.start(&t.id);
                } else {
                    pressure = e.spec.slots - (self.capacity - self.reserved());
                }
            }
            self.queue.push(t);
        }
        // Once the last waiter disappears there is no reason to keep probing.
        // Retain the reservation through actual child cleanup. New arrivals
        // during cancellation join the next launch.
        let demanded: std::collections::BTreeSet<_> = self.queue.iter().map(|t| &t.id).collect();
        let mut evict = vec![];
        let mut candidates = vec![];
        for (id, e) in &mut self.entries {
            if !demanded.contains(id) {
                if let Some(cancel) = e.cancel.take() {
                    let _ = cancel.send(());
                    e.state = State::Draining;
                }
                if e.fresh && e.active == 0 && e.state == State::Ready {
                    evict.push(id.clone());
                    pressure = pressure.saturating_sub(e.spec.slots);
                    e.fresh = false;
                    continue;
                }
            }
            e.fresh = false;
            if e.state == State::Draining {
                pressure = pressure.saturating_sub(e.spec.slots);
            }
            if e.state != State::Ready || e.active > 0 {
                continue;
            }
            if self.closing || e.idle_since.elapsed() >= Duration::from_millis(e.spec.idle_ms) {
                evict.push(id.clone());
                pressure = pressure.saturating_sub(e.spec.slots);
            } else {
                candidates.push((e.idle_since, id.clone(), e.spec.slots));
            }
        }
        candidates.sort();
        for (_, id, slots) in candidates {
            if pressure == 0 {
                break;
            }
            pressure = pressure.saturating_sub(slots);
            evict.push(id);
        }
        for id in evict {
            self.stop(&id);
        }
    }
}
