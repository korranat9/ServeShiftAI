//! The registry writer lock must already be held by the daemon.
//! Keep media I/O off the scheduler's lock and never journal prompts or credentials.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

pub const DEFAULT_MAX_JOBS_PER_SERVICE: usize = 50;
pub const DEFAULT_MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retention {
    pub max_jobs_per_service: usize,
    pub max_bytes: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            max_jobs_per_service: DEFAULT_MAX_JOBS_PER_SERVICE,
            max_bytes: DEFAULT_MAX_ARCHIVE_BYTES,
        }
    }
}

impl Retention {
    pub fn validate(self) -> Result<()> {
        ensure!(
            (1..=10_000).contains(&self.max_jobs_per_service),
            "archive max_jobs_per_service must be between 1 and 10000"
        );
        ensure!(
            (1..=100_u64 * 1024 * 1024 * 1024).contains(&self.max_bytes),
            "archive max_bytes must be positive and at most 100 GiB"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ArchiveStats {
    pub service_jobs: usize,
    pub stored_media: usize,
    pub stored_bytes: u64,
    pub max_jobs_per_service: usize,
    pub max_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteResult {
    Deleted,
    NotFound,
    Running,
}

#[derive(Clone, Debug, Serialize)]
pub struct Job {
    pub prompt_id: String,
    pub state: String,
    pub created: i64,
    pub mime: String,
    pub size_bytes: u64,
}

#[derive(Clone)]
pub struct Jobs {
    db: Arc<Mutex<Connection>>,
    retention: Retention,
}

impl Jobs {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_retention(path, Retention::default())
    }

    pub fn open_with_retention(path: &Path, retention: Retention) -> Result<Self> {
        retention.validate()?;
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS renders (
            id TEXT PRIMARY KEY, service TEXT NOT NULL, state TEXT NOT NULL,
            created INTEGER NOT NULL DEFAULT(unixepoch()), video BLOB,
            mime TEXT NOT NULL DEFAULT 'video/mp4');
            CREATE INDEX IF NOT EXISTS render_service ON renders(service, created);
            UPDATE renders SET state='interrupted' WHERE state='running';",
        )?;
        let mut columns = db.prepare("PRAGMA table_info(renders)")?;
        let has_mime = columns
            .query_map([], |r| r.get::<_, String>(1))?
            .any(|name| name.is_ok_and(|n| n == "mime"));
        drop(columns);
        if !has_mime {
            db.execute_batch(
                "ALTER TABLE renders ADD COLUMN mime TEXT NOT NULL DEFAULT 'video/mp4';",
            )?;
        }
        let pruned = {
            let tx = db.unchecked_transaction()?;
            let count = prune_conn(&tx, retention, None)?;
            tx.commit()?;
            count
        };
        if pruned > 0 {
            let _ = db.execute_batch("PRAGMA incremental_vacuum;");
        }
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            retention,
        })
    }

    pub fn start(&self, service: &str, id: &str) -> Result<()> {
        self.db.lock().expect("jobs").execute(
            "INSERT INTO renders(id,service,state) VALUES(?,?,'running')",
            params![id, service],
        )?;
        Ok(())
    }

    /// Return the state committed to the archive for the terminal event.
    pub fn finish(&self, id: &str, state: &str, media: Option<(&[u8], &str)>) -> Result<String> {
        // A single oversized output cannot fit even in an empty archive.
        // Avoid writing its blob or expiring previously retained media.
        let (state, media) =
            if media.is_some_and(|(bytes, _)| bytes.len() as u64 > self.retention.max_bytes) {
                ("expired", None)
            } else {
                (state, media)
            };
        let db = self.db.lock().expect("jobs");
        let pruned = {
            let tx = db.unchecked_transaction()?;
            let service: Option<String> = tx
                .query_row(
                    "SELECT service FROM renders WHERE id=? AND state='running'",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(service) = service else {
                anyhow::bail!("unknown job");
            };
            let (blob, mime) = match media {
                Some((bytes, mime)) => (Some(bytes), mime),
                None => (None, "video/mp4"),
            };
            ensure!(
                tx.execute(
                    "UPDATE renders SET state=?, video=?, mime=? WHERE id=? AND state='running'",
                    params![state, blob, mime, id]
                )? == 1,
                "unknown job"
            );
            let pruned = prune_conn(&tx, self.retention, Some((&service, id)))?;
            tx.commit()?;
            pruned
        };
        if pruned > 0 {
            let _ = db.execute_batch("PRAGMA incremental_vacuum;");
        }
        Ok(state.to_owned())
    }

    pub fn list(&self, service: &str, id: Option<&str>) -> Result<Vec<Job>> {
        let db = self.db.lock().expect("jobs");
        let mut q = db.prepare(
            "SELECT id,state,created,mime,COALESCE(LENGTH(video),0) FROM renders
             WHERE service=? AND (?2 IS NULL OR id=?2)
             ORDER BY created DESC,rowid DESC LIMIT 50",
        )?;
        Ok(q.query_map(params![service, id], |r| {
            Ok(Job {
                prompt_id: r.get(0)?,
                state: r.get(1)?,
                created: r.get(2)?,
                mime: r.get(3)?,
                size_bytes: r.get::<_, i64>(4)?.max(0) as u64,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn media(&self, service: &str, id: &str) -> Result<Option<(Vec<u8>, String)>> {
        Ok(self
            .db
            .lock()
            .expect("jobs")
            .query_row(
                "SELECT video,mime FROM renders WHERE service=? AND id=? AND state='success' AND video IS NOT NULL",
                params![service, id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    pub fn delete(&self, service: &str, id: &str) -> Result<DeleteResult> {
        let db = self.db.lock().expect("jobs");
        let state: Option<String> = db
            .query_row(
                "SELECT state FROM renders WHERE service=? AND id=?",
                params![service, id],
                |r| r.get(0),
            )
            .optional()?;
        match state.as_deref() {
            None => Ok(DeleteResult::NotFound),
            Some("running") => Ok(DeleteResult::Running),
            Some(_) => {
                db.execute(
                    "DELETE FROM renders WHERE service=? AND id=? AND state!='running'",
                    params![service, id],
                )?;
                let _ = db.execute_batch("PRAGMA incremental_vacuum;");
                Ok(DeleteResult::Deleted)
            }
        }
    }

    pub fn stats(&self, service: &str) -> Result<ArchiveStats> {
        let db = self.db.lock().expect("jobs");
        let service_jobs: i64 = db.query_row(
            "SELECT COUNT(*) FROM renders WHERE service=?",
            params![service],
            |r| r.get(0),
        )?;
        let (stored_media, stored_bytes): (i64, i64) = db.query_row(
            "SELECT COUNT(*), COALESCE(SUM(LENGTH(video)), 0) FROM renders WHERE video IS NOT NULL AND service=?",
            [service],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(ArchiveStats {
            service_jobs: service_jobs.max(0) as usize,
            stored_media: stored_media.max(0) as usize,
            stored_bytes: stored_bytes.max(0) as u64,
            max_jobs_per_service: self.retention.max_jobs_per_service,
            max_bytes: self.retention.max_bytes,
        })
    }
}

fn prune_conn(
    conn: &Connection,
    retention: Retention,
    keep: Option<(&str, &str)>,
) -> Result<usize> {
    let mut pruned = 0;
    let services: Vec<String> = match keep {
        Some((service, _)) => vec![service.to_string()],
        None => {
            let mut q = conn.prepare("SELECT DISTINCT service FROM renders")?;
            q.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        }
    };
    let keep_id = keep.map(|(_, id)| id).unwrap_or("");
    for service in services {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM renders WHERE service=? AND state!='running'",
            params![service],
            |r| r.get(0),
        )?;
        let limit = i64::try_from(retention.max_jobs_per_service).unwrap_or(i64::MAX);
        if count > limit {
            let excess = count - limit;
            let mut q = conn.prepare(
                "SELECT id FROM renders WHERE service=? AND state!='running'
                 ORDER BY (id = ?2) ASC, created ASC, rowid ASC LIMIT ?3",
            )?;
            let ids: Vec<String> = q
                .query_map(params![service, keep_id, excess], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for old in ids {
                pruned += conn.execute("DELETE FROM renders WHERE id=?", params![old])?;
            }
        }
    }
    let mut total: u64 = conn
        .query_row(
            "SELECT COALESCE(SUM(LENGTH(video)), 0) FROM renders WHERE video IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0),
        )?
        .max(0) as u64;
    while total > retention.max_bytes {
        let victim: Option<(String, i64)> = conn
            .query_row(
                "SELECT id, LENGTH(video) FROM renders
                 WHERE state!='running' AND video IS NOT NULL
                 ORDER BY (id = ?1) ASC, created ASC, rowid ASC LIMIT 1",
                params![keep_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((victim_id, size)) = victim else {
            break;
        };
        conn.execute(
            "UPDATE renders SET video=NULL,
             state=CASE WHEN state='success' THEN 'expired' ELSE state END
             WHERE id=?",
            params![victim_id],
        )?;
        total = total.saturating_sub(size.max(0) as u64);
        pruned += 1;
    }
    Ok(pruned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_jobs_are_never_replayed() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("store.sqlite");
        let db = Jobs::open(&path)?;
        db.start("a", "one")?;
        db.finish("one", "success", Some((b"data", "video/mp4")))?;
        db.start("a", "two")?;
        drop(db);
        let db = Jobs::open(&path)?;
        assert_eq!(db.list("a", Some("two"))?[0].state, "interrupted");
        assert!(db.media("b", "one")?.is_none());
        assert_eq!(
            db.media("a", "one")?.unwrap(),
            (b"data".to_vec(), "video/mp4".to_string())
        );
        Ok(())
    }

    #[test]
    fn oversized_result_does_not_displace_other_services() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let db = Jobs::open_with_retention(
            &temp.path().join("store.sqlite"),
            Retention {
                max_jobs_per_service: 3,
                max_bytes: 8,
            },
        )?;
        db.start("still", "first")?;
        assert_eq!(
            db.finish("first", "success", Some((b"12345678", "image/png")))?,
            "success"
        );
        db.start("video", "second")?;
        assert_eq!(
            db.finish("second", "success", Some((b"123456789", "video/mp4")))?,
            "expired"
        );
        assert_eq!(db.list("video", Some("second"))?[0].state, "expired");
        assert!(db.media("video", "second")?.is_none());
        assert_eq!(db.media("still", "first")?.unwrap().0, b"12345678");
        Ok(())
    }

    #[test]
    fn migrates_legacy_renders_schema() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("legacy.sqlite");
        {
            let raw = Connection::open(&path)?;
            raw.execute_batch(
                "CREATE TABLE renders (
                id TEXT PRIMARY KEY, service TEXT NOT NULL, state TEXT NOT NULL,
                created INTEGER NOT NULL DEFAULT(unixepoch()), video BLOB);
                INSERT INTO renders(id,service,state,video) VALUES('old','wan','success',X'010203');",
            )?;
        }
        let db = Jobs::open(&path)?;
        assert_eq!(
            db.media("wan", "old")?.unwrap(),
            (vec![1, 2, 3], "video/mp4".to_string())
        );
        Ok(())
    }

    #[test]
    fn bounded_retention_expires_blobs_and_prunes_oldest_rows() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("bounded.sqlite");
        let db = Jobs::open_with_retention(
            &path,
            Retention {
                max_jobs_per_service: 3,
                max_bytes: 10,
            },
        )?;
        db.start("wan", "running")?;
        db.start("wan", "j1")?;
        db.finish("j1", "success", Some((b"123456", "image/png")))?;
        db.start("wan", "j2")?;
        db.finish("j2", "success", Some((b"abcdef", "image/png")))?;
        // Total 12 > 10: j1 media expires while j2 remains stored and running stays intact.
        assert_eq!(db.list("wan", Some("j1"))?[0].state, "expired");
        assert!(db.media("wan", "j1")?.is_none());
        assert_eq!(
            db.media("wan", "j2")?.unwrap(),
            (b"abcdef".to_vec(), "image/png".to_string())
        );
        assert_eq!(db.list("wan", Some("running"))?[0].state, "running");

        // Exceed per-service job cap (3 terminal jobs): oldest terminal row j1 is deleted.
        db.start("wan", "j3")?;
        db.finish("j3", "error", None)?;
        db.start("wan", "j4")?;
        db.finish("j4", "success", Some((b"xy", "video/mp4")))?;
        assert!(db.list("wan", Some("j1"))?.is_empty());
        assert_eq!(db.list("wan", Some("running"))?[0].state, "running");
        assert_eq!(db.stats("wan")?.stored_bytes, 8);

        assert_eq!(db.delete("wan", "running")?, DeleteResult::Running);
        assert_eq!(db.delete("wan", "j2")?, DeleteResult::Deleted);
        assert_eq!(db.delete("wan", "j2")?, DeleteResult::NotFound);
        assert_eq!(db.stats("wan")?.stored_bytes, 2);
        Ok(())
    }
}
