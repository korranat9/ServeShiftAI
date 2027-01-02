//! Single-host scheduler. Only the coordinator mutates service state.
//! Lifecycle tasks never hold the admission lock during network or process I/O.
mod commands;
mod idle;
mod lifecycle;
mod placement;
pub mod telemetry;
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
    pub pinned: bool,
    pub idle_wait_ms: Option<u64>,
    pub blocked_by: Option<&'static str>,
    pub devices: Vec<String>,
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
    pub host: Option<telemetry::Host>,
    pub profiles: BTreeMap<String, u16>,
    pub command_ids: Vec<String>,
    pub idle_cooldowns: BTreeMap<String, u64>,
    pub free: registry::resources::Budget,
    pub catalog: Catalog,
    pub capacity: u16,
    pub reserved: u16,
    pub services: Vec<Status>,
    pub queue: Vec<Waiting>,
}

struct Entry {
    pinned: bool,
    manual: Option<Instant>,
    devices: Vec<String>,
    spec: Service,
    state: State,
    active: u16,
    idle_since: Instant,
    eligible: Option<(Instant, Vec<String>)>,
    ready_since: Option<std::time::Instant>,
    instance: Option<Instance>,
    starts: u64,
    error: Option<&'static str>,
    fresh: bool,
    cancel: Option<oneshot::Sender<()>>,
}
impl Entry {
    fn new(spec: Service) -> Self {
        Self {
            pinned: false,
            manual: None,
            devices: vec![],
            spec,
            state: State::Cold,
            active: 0,
            idle_since: Instant::now(),
            eligible: None,
            ready_since: None,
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
    Stopped(String, Result<(), Instance>, bool),
    Released(String),
}
struct Inner {
    released: BTreeMap<String, std::time::Instant>,
    host: Option<telemetry::Host>,
    catalog: Catalog,
    capacity: u16,
    profiles: Profiles,
    commands: Profiles,
    allow_commands: bool,
    cooldowns: BTreeMap<String, u64>,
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
        let commands = store.idle_commands()?;
        let cooldowns = store.cooldowns()?;
        let mut profiles = profiles;
        for (id, profile) in &commands {
            anyhow::ensure!(
                profiles.insert(id.clone(), profile.clone()).is_none(),
                "duplicate operator profile"
            );
        }
        anyhow::ensure!(
            commands::valid(&catalog, &commands),
            "invalid idle command binding"
        );
        registry::validate(&catalog, &profiles, capacity, listen)?;
        let entries = catalog
            .services
            .iter()
            .map(|s| (s.id.clone(), Entry::new(s.clone())))
            .collect();
        let (tx, rx) = mpsc::unbounded_channel();
        let inner = Arc::new(Mutex::new(Inner {
            host: None,
            released: BTreeMap::new(),
            commands,
            allow_commands: false,
            cooldowns,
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
    pub fn monitor(&self) {
        tokio::spawn(telemetry::run(self.clone()));
    }
    pub fn snapshot(&self) -> Snapshot {
        let a = self.inner.lock().expect("scheduler");
        Snapshot {
            command_ids: a.commands.keys().cloned().collect(),
            idle_cooldowns: a
                .cooldowns
                .iter()
                .filter_map(|(id, until)| {
                    until
                        .checked_sub(idle::seconds())
                        .filter(|s| *s > 0)
                        .map(|s| (id.clone(), s))
                })
                .collect(),
            profiles: a
                .profiles
                .iter()
                .map(|(id, p)| (id.clone(), p.port))
                .collect(),
            host: a.host.as_ref().filter(|h| h.fresh()).cloned(),
            free: a.free(),
            catalog: a.catalog.clone(),
            capacity: a.capacity,
            reserved: a.reserved(),
            services: a
                .entries
                .values()
                .map(|e| Status {
                    pinned: e.pinned,
                    idle_wait_ms: e.countdown(),
                    blocked_by: if e.reserved() { None } else { a.blocked(e) },
                    devices: if e.reserved() {
                        e.devices.clone()
                    } else {
                        vec![]
                    },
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
                        _ => a.place(&a.entries[&t.id].spec).err().unwrap_or("priority"),
                    },
                })
                .collect(),
        }
    }
    pub fn validate_install(&self, next: &Catalog) -> Result<(), Failure> {
        let a = self.inner.lock().expect("scheduler");
        if !commands::valid(next, &a.commands) {
            return Err(Failure::Invalid);
        }
        registry::validate(next, &a.profiles, a.capacity, a.listen).map_err(|_| Failure::Invalid)
    }

    pub fn update(&self, mut next: Catalog) -> Result<u64, Failure> {
        let mut a = self.inner.lock().expect("scheduler");
        if a.closing {
            return Err(Failure::Shutdown);
        }
        if next.revision != a.catalog.revision {
            return Err(Failure::Conflict);
        }
        if next.budget != a.catalog.budget && (a.reserved() > 0 || !a.queue.is_empty()) {
            return Err(Failure::Conflict);
        }
        if !commands::valid(&next, &a.commands) {
            return Err(Failure::Invalid);
        }
        registry::validate(&next, &a.profiles, a.capacity, a.listen)
            .map_err(|_| Failure::Invalid)?;
        for (id, e) in &a.entries {
            if (e.reserved() || e.manual.is_some() || a.queue.iter().any(|t| t.id == *id))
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
        self.acquire_for(|s| s.aliases.iter().any(|v| v == alias))
            .await
    }
    pub async fn route(&self, id: &str, path: &str, method: &str) -> Result<Lease, Failure> {
        self.acquire_for(|s| s.id == id && s.operations.iter().any(|o| o.matches(method, path)))
            .await
    }
    pub async fn acquire_for(&self, accept: impl Fn(&Service) -> bool) -> Result<Lease, Failure> {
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
                .find(|s| s.enabled && s.idle.is_none() && accept(s))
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
    pub fn control(&self, id: &str, action: &str) -> Result<(), Failure> {
        let mut a = self.inner.lock().expect("scheduler");
        if a.closing {
            return Err(Failure::Shutdown);
        }
        let e = a.entries.get(id).ok_or(Failure::Unknown)?;
        if (e.spec.idle.is_some() && action == "start")
            || (action == "auto" && a.commands.contains_key(id) && !a.allow_commands)
        {
            return Err(Failure::Invalid);
        }
        let mut manual = None;
        let placement = match action {
            "stop" | "auto" => None,
            "start" if e.state == State::Ready || e.state == State::Starting => None,
            "start" if !e.reserved() => match a.place(&e.spec) {
                Ok(devices) => Some(devices),
                Err(_) => {
                    let blockers = a.blockers(&e.spec);
                    if blockers.is_empty()
                        || blockers.iter().any(|id| a.entries[id].spec.idle.is_none())
                        || !a.queue.is_empty()
                        || a.entries.values().any(|x| x.manual.is_some())
                    {
                        return Err(Failure::Conflict);
                    }
                    manual = Some(Instant::now());
                    None
                }
            },
            "start" => return Err(Failure::Conflict),
            _ => return Err(Failure::Unknown),
        };
        let enabled = action != "stop";
        if enabled != e.spec.enabled {
            let mut next = a.catalog.clone();
            next.services
                .iter_mut()
                .find(|s| s.id == id)
                .unwrap()
                .enabled = enabled;
            next.revision = a
                .store
                .save(&next, &a.profiles, a.capacity, a.listen)
                .map_err(|_| Failure::Storage)?;
            a.catalog = next;
        }
        let entry = a.entries.get_mut(id).unwrap();
        entry.spec.enabled = enabled;
        entry.eligible = None;
        if action == "auto" && entry.spec.idle.is_some() && !entry.reserved() {
            entry.state = State::Cold;
            entry.error = None;
        }
        entry.pinned = action == "start";
        entry.manual = manual;
        if let Some(devices) = placement {
            a.start(id, devices);
        }
        if !enabled {
            if a.entries[id].error == Some("stop_failed") {
                a.stop(id, true);
            }
            let mut kept = Vec::new();
            for t in a.queue.drain(..) {
                if t.id == id {
                    let _ = t.reply.send(Err(Failure::Shutdown));
                } else {
                    kept.push(t)
                }
            }
            a.queue = kept;
        }
        self.notify.notify_one();
        Ok(())
    }
    pub fn drain(&self, id: &str) -> Result<(), Failure> {
        let mut a = self.inner.lock().expect("scheduler");
        let e = a.entries.get(id).ok_or(Failure::Unknown)?;
        if e.spec.idle.is_some()
            || e.active() > 0
            || e.state != State::Ready
            || a.queue.iter().any(|t| t.id == id)
        {
            return Err(Failure::Conflict);
        }
        a.entries.get_mut(id).unwrap().pinned = false;
        a.stop(id, true);
        Ok(())
    }
    pub fn close(&self) {
        let mut a = self.inner.lock().expect("scheduler");
        a.closing = true;
        for e in a.entries.values_mut() {
            e.manual = None;
            e.pinned = false;
        }
        let failed: Vec<_> = a
            .entries
            .iter()
            .filter(|(_, e)| e.error == Some("stop_failed"))
            .map(|(id, _)| id.clone())
            .collect();
        for id in failed {
            a.stop(&id, true);
        }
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
    fn stop(&mut self, id: &str, force: bool) {
        let e = self.entries.get_mut(id).expect("registered");
        let Some(child) = e.instance.take() else {
            return;
        };
        e.state = State::Draining;
        let ms = e.spec.stop_ms;
        let tx = self.tx.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let _ = tx.send(Event::Stopped(id, child.stop(ms, force).await, force));
        });
    }
    fn start(&mut self, id: &str, devices: Vec<String>) {
        let e = self.entries.get_mut(id).expect("registered");
        e.manual = None;
        e.eligible = None;
        e.devices = devices;
        e.ready_since = None;
        e.state = State::Starting;
        let (cancel, rx) = oneshot::channel();
        e.cancel = Some(cancel);
        e.starts += 1;
        e.error = None;
        let tx = self.tx.clone();
        let devices = e.devices.clone();
        let live = self.catalog.budget.live;
        let profile = self.profiles.get(id).cloned();
        let guard = profile.as_ref().and_then(|_| self.store.child_guard().ok());
        let s = e.spec.clone();
        let client = self.client.clone();
        tokio::spawn(async move {
            let result =
                lifecycle::launch(&s, profile, &client, rx, live.then_some(devices), guard).await;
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
                Event::Stopped(id, result, forced) => {
                    let e = self.entries.get_mut(&id).expect("draining");
                    match result {
                        Ok(()) => {
                            e.record_release(&mut self.released);
                            e.state = State::Cold;
                            e.error = None;
                        }
                        Err(child) => {
                            e.state = State::Error;
                            e.error = Some("stop_failed");
                            e.instance = Some(child);
                            if !forced && (self.closing || !e.spec.enabled) {
                                // A failed automatic yield can race an explicit stop.
                                // Retry only a graceful attempt that still owns a child.
                                self.stop(&id, true);
                            }
                        }
                    }
                }
                Event::Started(id, result) => {
                    let e = self.entries.get_mut(&id).expect("starting");
                    e.cancel = None;
                    match result {
                        Err("cancelled") => {
                            e.record_release(&mut self.released);
                            e.state = State::Cold;
                        }
                        Ok(child) => {
                            e.state = State::Ready;
                            e.ready_since = Some(std::time::Instant::now());
                            e.instance = Some(child);
                            e.fresh = true;
                            e.idle_since = Instant::now();
                        }
                        Err(code) => {
                            e.record_release(&mut self.released);
                            e.pinned = false;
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
                e.record_release(&mut self.released);
                e.instance = None;
                e.pinned = false;
                e.error = Some("child_exited");
                e.state = State::Error;
            }
        }
        if let Some(h) = &self.host {
            self.released.retain(|_, at| *at >= h.created);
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
        let mut pressure = std::collections::BTreeSet::new();
        for t in pending {
            let e = &self.entries[&t.id];
            if e.error == Some("stop_failed") {
                let _ = t.reply.send(Err(Failure::Startup));
                continue;
            }
            if e.state == State::Ready
                && e.active() < e.spec.concurrency
                && (!pressure.contains(&t.id) || e.fresh)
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
            if matches!(e.state, State::Cold | State::Error)
                && e.active() == 0
                && pressure.is_empty()
            {
                match self.place(&e.spec) {
                    Ok(devices) => self.start(&t.id, devices),
                    Err(_) => pressure = self.blockers(&e.spec),
                }
            }
            self.queue.push(t);
        }
        if let Some((id, since)) = self
            .entries
            .iter()
            .find_map(|(id, e)| e.manual.map(|t| (id.clone(), t)))
        {
            let entry = &self.entries[&id];
            if now.duration_since(since) >= Duration::from_millis(entry.spec.queue_ms) {
                let e = self.entries.get_mut(&id).unwrap();
                e.manual = None;
                e.pinned = false;
                e.error = Some("queue_timeout");
                e.state = State::Error;
            } else if self.queue.is_empty() && !entry.reserved() {
                if let Ok(devices) = self.place(&entry.spec) {
                    self.start(&id, devices);
                } else {
                    pressure = self
                        .blockers(&entry.spec)
                        .into_iter()
                        .filter(|key| self.entries[key].spec.idle.is_some())
                        .collect();
                }
            }
        }
        let hot = self.check_temperatures();
        pressure.extend(
            self.entries
                .iter()
                .filter(|(_, e)| self.external_pressure(e))
                .map(|(id, _)| id.clone()),
        );
        // Once the last waiter disappears there is no reason to keep probing.
        // Retain the reservation through actual child cleanup. New arrivals
        // during cancellation join the next launch.
        let demanded: std::collections::BTreeSet<_> = self.queue.iter().map(|t| &t.id).collect();
        let mut evict = vec![];

        for (id, e) in &mut self.entries {
            if e.spec.idle.is_some() {
                if (hot.contains(id) && e.error == Some("stop_failed"))
                    || (e.state == State::Ready
                        && (self.closing
                            || !e.spec.enabled
                            || pressure.contains(id)
                            || hot.contains(id)))
                {
                    evict.push(id.clone());
                } else if e.state == State::Starting
                    && (self.closing || !e.spec.enabled || hot.contains(id))
                    && let Some(cancel) = e.cancel.take()
                {
                    let _ = cancel.send(());
                    e.state = State::Draining;
                }
                continue;
            }
            if !e.pinned && !demanded.contains(id) {
                if let Some(cancel) = e.cancel.take() {
                    let _ = cancel.send(());
                    e.state = State::Draining;
                }
                if e.fresh && e.active == 0 && e.state == State::Ready {
                    evict.push(id.clone());

                    e.fresh = false;
                    continue;
                }
            }
            e.fresh = false;
            if e.state == State::Ready
                && e.active == 0
                && !e.pinned
                && (self.closing
                    || !e.spec.enabled
                    || pressure.contains(id)
                    || e.idle_since.elapsed() >= Duration::from_millis(e.spec.idle_ms))
            {
                evict.push(id.clone());
            }
        }
        for id in evict {
            let entry = &self.entries[&id];
            let force = self.closing
                || !entry.spec.enabled
                || entry.spec.idle.is_none()
                || hot.contains(&id);
            self.stop(&id, force);
        }
        self.start_idle(now);
    }
}
