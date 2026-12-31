//! Opt-in workers. Demand is always evaluated before new background work.
use super::{Entry, Inner, State};
use std::{collections::BTreeMap, time::Duration};
use tokio::time::Instant;

impl Entry {
    pub(super) fn record_release(&mut self, released: &mut BTreeMap<String, std::time::Instant>) {
        self.idle_since = Instant::now();
        self.eligible = None;
        if self.spec.backend == registry::Backend::Process {
            for id in &self.devices {
                released.insert(id.clone(), std::time::Instant::now());
            }
        }
    }
    pub(super) fn countdown(&self) -> Option<u64> {
        let policy = self.spec.idle.as_ref()?;
        let (since, _) = self.eligible.as_ref()?;
        Some(
            policy
                .delay_ms
                .saturating_sub(since.elapsed().as_millis() as u64),
        )
    }
}

impl Inner {
    // Ignore the cooperative foreground worker's own CUDA context. A new
    // external compute client must be left alone. Missing sensors fail closed.
    pub(super) fn external_pressure(&self, entry: &Entry) -> bool {
        if !self.catalog.budget.live
            || entry.state != State::Ready
            || !entry.spec.idle.as_ref().is_some_and(|p| p.preemptible)
        {
            return false;
        }
        let Some(cards) = self
            .host
            .as_ref()
            .filter(|h| h.fresh())
            .and_then(|h| h.gpus.as_ref())
        else {
            return true;
        };
        let own = entry.instance.as_ref().and_then(|i| i.pid());
        entry.devices.iter().any(|id| {
            let Some(card) = cards.iter().find(|g| g.id == *id) else {
                return true;
            };
            let other = card
                .processes
                .iter()
                .filter(|(pid, _)| Some(*pid) != own)
                .fold(0u32, |v, (_, mb)| v.saturating_add(*mb));
            card.compute_mib.is_none() || other > 256 || card.free_mib < 512
        })
    }
    pub(super) fn blocked(&self, e: &Entry) -> Option<&'static str> {
        if let Some(policy) = &e.spec.idle {
            if !e.spec.enabled {
                return Some("paused");
            }
            if !self.queue.is_empty() || self.entries.values().any(|e| e.manual.is_some()) {
                return Some("request_queue");
            }
            if e.state == State::Error {
                if policy.restart_ms == 0 {
                    return Some("manual_resume");
                }
                if e.idle_since.elapsed() < Duration::from_millis(policy.restart_ms) {
                    return Some("restart_delay");
                }
            }
        }
        self.place(&e.spec).err()
    }
    pub(super) fn start_idle(&mut self, now: Instant) {
        if self.closing {
            return;
        }
        let ids: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| e.spec.idle.is_some() && !e.reserved())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let entry = &self.entries[&id];
            if self.blocked(entry).is_some() {
                self.entries.get_mut(&id).unwrap().eligible = None;
                continue;
            }
            let Ok(devices) = self.place(&entry.spec) else {
                continue;
            };
            let entry = self.entries.get_mut(&id).unwrap();
            if entry
                .eligible
                .as_ref()
                .is_none_or(|(_, previous)| *previous != devices)
            {
                entry.eligible = Some((now, devices.clone()));
            }
            if entry.countdown() == Some(0) {
                self.start(&id, devices);
            }
        }
    }
}
