//! Validated configuration and durable, versioned registry updates.
//! No process launching or network I/O belongs in this crate.
pub mod accounts;
pub mod contract;
pub mod contract_input;
mod idle;
pub mod jobs;
pub mod resources;
pub mod workflows;
use anyhow::{Result, ensure};
use resources::{Budget, Request};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::{Path, PathBuf},
};

pub const MAX_SERVICES: usize = 128;
pub type Profiles = BTreeMap<String, Profile>;

/// Only owner-created commands can be read back through the owner API.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub executable: PathBuf,
    /// Optional isolated working directory, also used as HOME.
    #[serde(default)]
    pub work_dir: Option<PathBuf>,
    pub args: Vec<String>,
    pub port: u16,
    // A missing user executable must not prevent sign-in to repair it.
    #[serde(skip)]
    pub saved_command: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Mock,
    Http,
    Process,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct IdlePolicy {
    pub delay_ms: u64,
    pub preemptible: bool,
    #[serde(default)]
    pub whole_host: bool,
    /// Zero requires an explicit resume after a worker exits unexpectedly.
    #[serde(default)]
    pub restart_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal: Option<ThermalPolicy>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ThermalPolicy {
    pub cutoff_c: i16,
    pub cooldown_s: u64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    #[default]
    Chat,
    ChatResponses,
    Embeddings,
    Speech,
    Detection,
    Comfy,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Service {
    #[serde(default)]
    pub protocol: Protocol,
    #[serde(default)]
    pub idle: Option<IdlePolicy>,
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub aliases: Vec<String>,
    pub model: String,
    #[serde(default)]
    pub operations: Vec<contract::Operation>,
    pub backend: Backend,
    /// Mock uses zero. Managed processes must match the local profile.
    pub port: u16,
    pub readiness: String,
    pub slots: u16,
    #[serde(default)]
    pub resources: Request,
    pub priority: u8,
    pub concurrency: u16,
    pub queue_ms: u64,
    pub startup_ms: u64,
    pub idle_ms: u64,
    pub stop_ms: u64,
}

fn token(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_./:".contains(&c))
}

pub fn validate(catalog: &Catalog, profiles: &Profiles, capacity: u16, listen: u16) -> Result<()> {
    let services = &catalog.services;
    catalog.budget.validate()?;
    ensure!(services.len() <= MAX_SERVICES, "too many services");
    let mut ids = BTreeSet::new();
    let mut aliases = BTreeSet::new();
    let mut ports = BTreeSet::new();
    for (id, p) in profiles {
        ensure!(
            token(id)
                && p.executable.is_absolute()
                && (p.saved_command || p.executable.is_file())
                && p.work_dir
                    .as_ref()
                    .is_none_or(|dir| dir.is_absolute() && (p.saved_command || dir.is_dir())),
            "invalid operator profile"
        );
        ensure!(
            p.port == 0 || (p.port >= 1024 && p.port != listen && ports.insert(p.port)),
            "invalid or duplicate profile port"
        );
        ensure!(
            p.args.len() <= 128 && p.args.iter().all(|a| a.len() <= 4096 && !a.contains('\0')),
            "invalid profile arguments"
        );
    }
    for s in services {
        catalog.budget.check(&s.resources)?;
        ensure!(
            token(&s.id)
                && s.id.len() <= 48
                && !s.id.contains(['/', ':', '.'])
                && ids.insert(&s.id),
            "invalid or duplicate service id"
        );
        ensure!(
            !s.name.trim().is_empty()
                && s.name.len() <= 96
                && !s.name.chars().any(char::is_control),
            "invalid display name"
        );
        if s.protocol != Protocol::Chat {
            ensure!(
                s.idle.is_none() && s.operations.is_empty() && s.backend != Backend::Mock,
                "native protocols require a live engine"
            );
        }
        if let Some(policy) = &s.idle {
            if let Some(thermal) = &policy.thermal {
                ensure!(
                    s.backend == Backend::Process
                        && (40..=90).contains(&thermal.cutoff_c)
                        && (1..=86400).contains(&thermal.cooldown_s),
                    "invalid thermal policy"
                );
            }
            ensure!(
                s.aliases.is_empty()
                    && s.operations.is_empty()
                    && s.model.is_empty()
                    && s.port == 0
                    && s.backend != Backend::Http,
                "idle work cannot expose routes or control external servers"
            );
            ensure!(
                (100..=86400000).contains(&policy.delay_ms)
                    && (policy.restart_ms == 0 || (1000..=86400000).contains(&policy.restart_ms)),
                "invalid idle grace or restart delay"
            );
            if s.backend == Backend::Process {
                ensure!(
                    catalog.budget.live && s.resources.gpu_count > 0 && s.resources.exclusive,
                    "idle GPU workers require live exclusive placement"
                );
            }
        } else if s.protocol == Protocol::Comfy {
            ensure!(
                s.model.is_empty()
                    && s.aliases.is_empty()
                    && s.concurrency == 1
                    && s.port != 0
                    && services
                        .iter()
                        .all(|other| other.id == s.id || other.port != s.port),
                "ComfyUI needs a dedicated single-job server"
            );
        } else {
            ensure!(
                s.backend != Backend::Process || s.port != 0,
                "worker profile is idle-only"
            );
            ensure!(
                (s.operations.is_empty() && token(&s.model) && (1..=16).contains(&s.aliases.len()))
                    || (!s.operations.is_empty() && s.aliases.is_empty()),
                "invalid model or alias count"
            );
        }
        contract::validate(&s.operations)?;
        for alias in &s.aliases {
            ensure!(
                token(alias) && aliases.insert(alias),
                "invalid or duplicate alias"
            );
        }
        ensure!(
            s.readiness.starts_with('/')
                && token(&s.readiness)
                && !s.readiness.contains("//")
                && !s.readiness.contains(".."),
            "invalid readiness path"
        );
        ensure!(
            (1..=capacity).contains(&s.slots)
                && s.priority <= 3
                && (1..=128).contains(&s.concurrency),
            "invalid capacity, priority or concurrency"
        );
        ensure!(
            (10..=3600000).contains(&s.queue_ms)
                && (10..=600000).contains(&s.startup_ms)
                && (10..=600000).contains(&s.stop_ms)
                && (0..=86400000).contains(&s.idle_ms),
            "invalid timeouts"
        );
        match s.backend {
            Backend::Mock => ensure!(s.port == 0, "mock port must be zero"),
            Backend::Http => ensure!(
                s.port >= 1024 && s.port != listen && !ports.contains(&s.port),
                "invalid external port"
            ),
            Backend::Process => ensure!(
                profiles.get(&s.id).is_some_and(|p| p.port == s.port),
                "missing or mismatched local launch profile"
            ),
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub revision: u64,
    pub services: Vec<Service>,
    #[serde(default)]
    pub budget: Budget,
}

#[derive(Deserialize)]
struct Stored {
    services: Vec<Service>,
    budget: Budget,
}

pub struct Store {
    db: Connection,
    _lock: File,
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_setup(path, false)
    }
    pub fn open_with_setup(path: &Path, allow_setup: bool) -> Result<Self> {
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)?;
        lock.try_lock()
            .map_err(|_| anyhow::anyhow!("registry already in use"))?;
        let db = Connection::open(path)?;
        // SQLite requires this before the first table. Existing archives keep
        // their own page layout and must never be rebuilt during startup.
        if db.query_row("PRAGMA page_count", [], |r| r.get::<_, i64>(0))? == 0 {
            db.execute_batch("PRAGMA auto_vacuum = INCREMENTAL;")?;
            if allow_setup {
                db.execute_batch("CREATE TABLE initial_setup (id INTEGER PRIMARY KEY CHECK(id=1)); INSERT INTO initial_setup VALUES(1);")?;
            }
        }
        db.execute_batch("CREATE TABLE IF NOT EXISTS idle_commands (id TEXT PRIMARY KEY, profile TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS idle_cooldowns (gpu TEXT PRIMARY KEY, until_s INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS catalog (singleton INTEGER PRIMARY KEY CHECK(singleton=1), revision INTEGER NOT NULL, services TEXT NOT NULL);
            INSERT OR IGNORE INTO catalog VALUES(1,0,'[]');")?;
        Ok(Self { db, _lock: lock })
    }
    /// A trusted foreground child holds this lock via stdin. On abrupt
    /// daemon death a replacement must wait until the previous child exits.
    pub fn child_guard(&self) -> std::io::Result<File> {
        self._lock.try_clone()
    }
    pub fn load(&self) -> Result<Catalog> {
        let (revision, data): (u64, String) = self.db.query_row(
            "SELECT revision,services FROM catalog WHERE singleton=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // Revision zero and early previews stored just the list.
        let (services, budget) = if data.starts_with('[') {
            (serde_json::from_str(&data)?, Budget::default())
        } else {
            let row: Stored = serde_json::from_str(&data)?;
            (row.services, row.budget)
        };
        Ok(Catalog {
            revision,
            services,
            budget,
        })
    }
    /// Compare-and-swap the whole registry so aliases never transition independently.
    pub fn save(
        &self,
        candidate: &Catalog,
        profiles: &Profiles,
        capacity: u16,
        listen: u16,
    ) -> Result<u64> {
        validate(candidate, profiles, capacity, listen)?;
        let count = self.db.execute(
            "UPDATE catalog SET revision=revision+1, services=? WHERE singleton=1 AND revision=?",
            rusqlite::params![
                serde_json::to_string(
                    &serde_json::json!({"services":candidate.services,"budget":candidate.budget})
                )?,
                candidate.revision
            ],
        )?;
        ensure!(count == 1, "stale revision");
        Ok(candidate.revision + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_registry_uses_incremental_vacuum_before_creating_tables() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("new.db");
        let store = Store::open(&path)?;
        let jobs = jobs::Jobs::open(&path)?;
        let mode: i64 = store.db.query_row("PRAGMA auto_vacuum", [], |r| r.get(0))?;
        assert_eq!(mode, 2);
        jobs.start("wan", "video")?;
        jobs.finish(
            "video",
            "success",
            Some((&vec![0u8; 512 * 1024], "video/mp4")),
        )?;
        let size = path.metadata()?.len();
        jobs.delete("wan", "video")?;
        assert!(path.metadata()?.len() < size);
        Ok(())
    }

    #[test]
    fn concurrent_open_stale_updates_and_recovery() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("registry.db");
        let db = Store::open(&path)?;
        assert!(Store::open(&path).is_err());
        let c = db.load()?;
        assert_eq!(db.save(&c, &Profiles::new(), 1, 8080)?, 1);
        assert!(db.save(&c, &Profiles::new(), 1, 8080).is_err());
        drop(db);
        assert_eq!(Store::open(&path)?.load()?.revision, 1);
        Ok(())
    }

    #[test]
    fn speech_and_detection_protocols_require_live_backends_and_aliases() {
        let base = |protocol, backend, port| Service {
            protocol,
            idle: None,
            id: "svc".into(),
            name: "Media".into(),
            enabled: true,
            aliases: vec!["media-v1".into()],
            model: "media-v1".into(),
            operations: vec![],
            backend,
            port,
            readiness: "/health".into(),
            slots: 1,
            resources: Request::default(),
            priority: 2,
            concurrency: 1,
            queue_ms: 5000,
            startup_ms: 5000,
            idle_ms: 1000,
            stop_ms: 1000,
        };
        for protocol in [Protocol::Speech, Protocol::Detection] {
            let valid = Catalog {
                revision: 0,
                services: vec![base(protocol, Backend::Http, 18600)],
                budget: Budget::default(),
            };
            assert!(validate(&valid, &Profiles::new(), 2, 8484).is_ok());

            let mock = Catalog {
                revision: 0,
                services: vec![base(protocol, Backend::Mock, 0)],
                budget: Budget::default(),
            };
            assert!(validate(&mock, &Profiles::new(), 2, 8484).is_err());
        }
    }
}
