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
                .filter(|(pid, _)| Some(*pid) != own && !owns_container(own, *pid))
                .fold(0u32, |v, (_, mb)| v.saturating_add(*mb));
            card.compute_mib.is_none() || other > 256 || card.free_mib < 512
        })
    }
    pub(super) fn blocked(&self, e: &Entry) -> Option<&'static str> {
        if let Some(policy) = &e.spec.idle {
            if !e.spec.enabled {
                return Some("paused");
            }
            if self.commands.contains_key(&e.spec.id) && !self.allow_commands {
                return Some("commands_disabled");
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

// Docker starts the compute process outside the foreground supervisor's
// process tree. Only discount a full, exact container ID in its cgroup.
#[cfg(target_os = "linux")]
fn owns_container(owner: Option<u32>, pid: u32) -> bool {
    let Some(owner) = owner else {
        return false;
    };
    let path = format!("/proc/{owner}/cwd/worker-{owner}.cid");
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && (64..=65).contains(&m.len()))
    {
        return false;
    }
    let Ok(id) = std::fs::read_to_string(path) else {
        return false;
    };
    std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
        .is_ok_and(|groups| matches_scope(id.trim(), &groups))
}

#[cfg(not(target_os = "linux"))]
fn owns_container(_: Option<u32>, _: u32) -> bool {
    false
}

#[cfg(any(target_os = "linux", test))]
fn matches_scope(id: &str, groups: &str) -> bool {
    id.len() == 64
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && groups
            .lines()
            .any(|line| line == format!("0::/system.slice/docker-{id}.scope"))
}

#[test]
fn only_the_owned_docker_scope_is_exempt() {
    let id = "a".repeat(64);
    let groups = format!("0::/system.slice/docker-{id}.scope\n");
    assert!(matches_scope(&id, &groups));
    assert!(!matches_scope(&id[..12], &groups));
    assert!(!matches_scope(&"b".repeat(64), &groups));
    assert!(!matches_scope(&id, &groups.replace("system", "user")));
}

pub(super) fn seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(super) fn below(temp: Option<i16>, limit: i16) -> bool {
    temp.is_some_and(|t| t > 0 && t < limit)
}

impl Inner {
    pub(super) fn cooling(&self, id: &str) -> bool {
        self.cooldowns
            .get(id)
            .is_some_and(|until| *until > seconds())
    }
    pub(super) fn check_temperatures(&mut self) -> std::collections::BTreeSet<String> {
        let mut stop = std::collections::BTreeSet::new();
        let cards = self
            .host
            .as_ref()
            .filter(|h| h.fresh())
            .and_then(|h| h.gpus.as_ref());
        for (id, e) in &self.entries {
            let Some(p) = e.spec.idle.as_ref().and_then(|i| i.thermal.as_ref()) else {
                continue;
            };
            if !matches!(e.state, State::Ready | State::Starting) && e.error != Some("stop_failed")
            {
                continue;
            }
            for gpu in &e.devices {
                let temp = cards
                    .and_then(|list| list.iter().find(|g| g.id == *gpu))
                    .and_then(|g| g.temperature);
                if !below(temp, p.cutoff_c) {
                    stop.insert(id.clone());
                    if self.cooling(gpu) {
                        continue;
                    }
                    let until = seconds() + p.cooldown_s + 1;
                    self.cooldowns.insert(gpu.clone(), until);
                    if self.store.cool(gpu, until).is_err() {
                        self.cooldowns.insert(gpu.clone(), u64::MAX);
                    }
                }
            }
        }
        stop
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Scheduler,
        telemetry::{Gpu, Host},
    };
    use registry::{Catalog, Profiles, Store};
    #[tokio::test]
    async fn hot_gpu_cools_across_restart_without_blocking_other_cards() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.sqlite");
        let open = || {
            Scheduler::open(
                Store::open(&db).unwrap(),
                Profiles::new(),
                2,
                8484,
                1,
                reqwest::Client::new(),
            )
            .unwrap()
        };
        let scheduler = open();
        let mut demo: Catalog =
            serde_json::from_str(include_str!("../../../examples/demo.json")).unwrap();
        let mut job = demo.services.remove(0);
        job.idle = Some(registry::IdlePolicy {
            delay_ms: 100,
            preemptible: true,
            whole_host: false,
            restart_ms: 0,
            thermal: Some(registry::ThermalPolicy {
                cutoff_c: 80,
                cooldown_s: 1800,
            }),
        });
        let gpu = |id: &str, t| Gpu {
            id: id.into(),
            name: "GPU".into(),
            total_mib: 8192,
            free_mib: 8000,
            utilization: Some(0),
            temperature: t,
            watts: None,
            fan: None,
            compute_mib: Some(0),
            processes: vec![],
        };
        {
            let mut a = scheduler.inner.lock().unwrap();
            let mut entry = Entry::new(job);
            entry.state = State::Ready;
            entry.devices = vec!["a".into(), "b".into()];
            a.entries.insert("demo".into(), entry);
            a.host = Some(Host {
                sampled_ms: 0,
                cpu_percent: 0.,
                threads: 8,
                ram_total_mib: 8192,
                ram_available_mib: 4096,
                gpus: Some(vec![gpu("a", Some(79)), gpu("b", Some(80))]),
                created: std::time::Instant::now(),
            });
            assert!(a.check_temperatures().contains("demo"));
            assert!(a.cooling("b"));
            assert!(!a.cooling("a"));
            a.host = None;
            assert!(a.check_temperatures().contains("demo"));
            assert!(a.cooling("a"));
        }
        drop(scheduler);
        let reopened = open();
        assert!(reopened.inner.lock().unwrap().cooling("b"));
        assert!(!below(None, 80));
        assert!(!below(Some(80), 80));
        assert!(below(Some(79), 80));
    }
}
