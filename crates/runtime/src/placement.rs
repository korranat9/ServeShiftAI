//! Deterministic admission with no external side effects.
use super::{Entry, Inner, State};
use registry::{Service, resources::Budget};
use std::collections::BTreeSet;

struct Free {
    budget: Budget,
    slots: u16,
    occupied: BTreeSet<String>,
}

impl Free {
    fn reserve(&mut self, e: &Entry) {
        let r = &e.spec.resources;
        self.slots -= e.spec.slots;
        self.budget.cpu_threads -= r.cpu_threads;
        self.budget.ram_mib -= r.ram_mib;
        for id in &e.devices {
            let mb = self.budget.gpus.get_mut(id).expect("validated device");
            *mb = if r.exclusive { 0 } else { *mb - r.vram_mib };
            self.occupied.insert(id.clone());
        }
    }
    fn fit(&self, s: &Service) -> Result<Vec<String>, &'static str> {
        let r = &s.resources;
        if self.slots < s.slots {
            return Err("slots");
        }
        if self.budget.cpu_threads < r.cpu_threads {
            return Err("cpu");
        }
        if self.budget.ram_mib < r.ram_mib {
            return Err("ram");
        }
        let mut choices: Vec<_> = self
            .budget
            .gpus
            .iter()
            .filter(|(id, mb)| {
                **mb >= r.vram_mib
                    && (!r.exclusive || !self.occupied.contains(*id))
                    && (r.gpu_ids.is_empty() || r.gpu_ids.contains(*id))
            })
            .map(|(id, mb)| (*mb, id))
            .collect();
        let n = usize::from(r.gpu_count);
        if choices.len() < n {
            return Err("vram_or_affinity");
        }
        // Best fit keeps large contiguous budgets available for future jobs.
        choices.sort();
        Ok(choices
            .into_iter()
            .take(n)
            .map(|(_, id)| id.clone())
            .collect())
    }
}

impl Inner {
    fn available(&self, excluded: &BTreeSet<String>) -> Free {
        let mut free = Free {
            budget: self.catalog.budget.clone(),
            slots: self.capacity,
            occupied: BTreeSet::new(),
        };
        for (id, e) in &self.entries {
            if e.reserved() && !excluded.contains(id) {
                free.reserve(e)
            }
        }
        if self.entries.iter().any(|(id, e)| {
            e.reserved()
                && !excluded.contains(id)
                && e.spec.idle.as_ref().is_some_and(|p| p.whole_host)
        }) {
            free.slots = 0;
        }
        if free.budget.live {
            let sample = self.host.as_ref().filter(|h| h.fresh());
            let mut cpu = sample.map_or(0, |h| {
                ((100.0 - h.cpu_percent).max(0.0) * h.threads as f32 / 100.0).floor() as u16
            });
            let mut ram = sample.map_or(0, |h| {
                h.ram_available_mib
                    .saturating_sub(512)
                    .min(u64::from(u32::MAX)) as u32
            });
            let mut observed = free.budget.gpus.clone();
            for (id, mb) in &mut observed {
                let device = sample
                    .and_then(|h| h.gpus.as_ref())
                    .and_then(|v| v.iter().find(|g| g.id == *id));
                *mb = device.map_or(0, |d| d.free_mib.saturating_sub(512));
            }
            // A sample taken before readiness cannot include the full launch.
            // Simulated work never appears in OS measurements. External servers
            // remain resident even when their gateway reservation is released.
            if let Some(h) = sample {
                for (id, e) in self.entries.iter().filter(|(_, e)| e.reserved()) {
                    let r = &e.spec.resources;
                    let pending = e.spec.backend == registry::Backend::Mock
                        || e.ready_since.is_none_or(|at| at >= h.created);
                    if !excluded.contains(id) && pending {
                        cpu = cpu.saturating_sub(r.cpu_threads);
                        ram = ram.saturating_sub(r.ram_mib);
                        for key in &e.devices {
                            let mb = observed.get_mut(key).expect("validated device");
                            *mb = mb.saturating_sub(r.vram_mib);
                        }
                    } else if excluded.contains(id)
                        && !pending
                        && e.spec.backend == registry::Backend::Process
                    {
                        cpu = cpu.saturating_add(r.cpu_threads);
                        ram = ram.saturating_add(r.ram_mib);
                        for key in &e.devices {
                            if h.gpus
                                .as_ref()
                                .is_some_and(|cards| cards.iter().any(|g| g.id == *key))
                            {
                                let mb = observed.get_mut(key).expect("validated device");
                                *mb = mb.saturating_add(r.vram_mib);
                            }
                        }
                    }
                }
            }
            free.budget.cpu_threads = free.budget.cpu_threads.min(cpu);
            free.budget.ram_mib = free.budget.ram_mib.min(ram);
            for (id, mb) in &mut free.budget.gpus {
                *mb = if self.released.contains_key(id) {
                    0
                } else {
                    (*mb).min(observed[id])
                };
            }
        }
        free
    }
    pub(super) fn free(&self) -> Budget {
        self.available(&BTreeSet::new()).budget
    }
    pub(super) fn place(&self, s: &Service) -> Result<Vec<String>, &'static str> {
        if self.catalog.budget.live && !self.host.as_ref().is_some_and(|h| h.fresh()) {
            return Err("telemetry");
        }
        let mut free = self.available(&BTreeSet::new());
        if let Some(policy) = &s.idle {
            if policy.whole_host && self.reserved() > 0 {
                return Err("host_in_use");
            }
            if free.budget.live {
                let host = self.host.as_ref().ok_or("telemetry")?;
                if policy.whole_host
                    && (host.cpu_percent > 25.0
                        || host
                            .gpus
                            .as_ref()
                            .is_none_or(|g| g.iter().any(|d| !d.quiet())))
                {
                    return Err("host_in_use");
                }
                if let Some(devices) = &host.gpus {
                    for g in devices.iter().filter(|g| !g.quiet()) {
                        free.budget.gpus.remove(&g.id);
                    }
                    let available = free.fit(s).is_ok();
                    for g in devices.iter().filter(|g| self.cooling(&g.id)) {
                        free.budget.gpus.remove(&g.id);
                    }
                    if available && free.fit(s).is_err() {
                        return Err("thermal_pause");
                    }
                    for g in devices.iter().filter(|g| {
                        policy
                            .thermal
                            .as_ref()
                            .is_some_and(|p| !super::idle::below(g.temperature, p.cutoff_c))
                    }) {
                        free.budget.gpus.remove(&g.id);
                    }
                    if available && free.fit(s).is_err() {
                        return Err("temperature");
                    }
                }
            }
        }
        free.fit(s)
    }
    /// Project which reservations would need to end. An active candidate
    /// drains naturally. A projection alone never frees actual capacity.
    pub(super) fn blockers(&self, s: &Service) -> BTreeSet<String> {
        if self.catalog.budget.live && !self.host.as_ref().is_some_and(|h| h.fresh()) {
            return BTreeSet::new();
        }
        let mut list: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| {
                e.reserved()
                    && !e.pinned
                    && e.error != Some("stop_failed")
                    && (e.state == State::Draining
                        || e.spec.idle.as_ref().is_none_or(|p| p.preemptible))
            })
            .map(|(id, e)| {
                (
                    e.state != State::Draining,
                    e.spec.idle.is_none(),
                    e.active() > 0 || e.state == State::Starting,
                    e.idle_since,
                    id,
                )
            })
            .collect();
        list.sort();
        let mut skip = BTreeSet::new();
        let mut added = vec![];
        for (_, _, _, _, id) in list {
            skip.insert(id.clone());
            added.push(id);
            if self.available(&skip).fit(s).is_ok() {
                for key in added.into_iter().rev() {
                    skip.remove(key);
                    if self.available(&skip).fit(s).is_err() {
                        skip.insert(key.clone());
                    }
                }
                return skip;
            }
        }
        BTreeSet::new()
    }
}
