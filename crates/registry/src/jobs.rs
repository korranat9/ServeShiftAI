//! The registry writer lock must already be held by the daemon.
//! Keep media I/O off the scheduler's lock and never journal prompts or credentials.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Serialize)]
pub struct Job {
    pub prompt_id: String,
    pub state: String,
    pub created: i64,
}

#[derive(Clone)]
pub struct Jobs(Arc<Mutex<Connection>>);

impl Jobs {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS renders (
            id TEXT PRIMARY KEY, service TEXT NOT NULL, state TEXT NOT NULL,
            created INTEGER NOT NULL DEFAULT(unixepoch()), video BLOB);
            CREATE INDEX IF NOT EXISTS render_service ON renders(service, created);
            UPDATE renders SET state='interrupted' WHERE state='running';",
        )?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }
    pub fn start(&self, service: &str, id: &str) -> Result<()> {
        self.0.lock().expect("jobs").execute(
            "INSERT INTO renders(id,service,state) VALUES(?,?,'running')",
            params![id, service],
        )?;
        Ok(())
    }
    pub fn finish(&self, id: &str, state: &str, video: Option<&[u8]>) -> Result<()> {
        ensure!(
            self.0.lock().expect("jobs").execute(
                "UPDATE renders SET state=?, video=? WHERE id=? AND state='running'",
                params![state, video, id]
            )? == 1,
            "unknown job"
        );
        Ok(())
    }
    pub fn list(&self, service: &str, id: Option<&str>) -> Result<Vec<Job>> {
        let db = self.0.lock().expect("jobs");
        let mut q=db.prepare("SELECT id,state,created FROM renders WHERE service=? AND (?2 IS NULL OR id=?2) ORDER BY created DESC,rowid DESC LIMIT 50")?;
        Ok(q.query_map(params![service, id], |r| {
            Ok(Job {
                prompt_id: r.get(0)?,
                state: r.get(1)?,
                created: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn video(&self, service: &str, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .0
            .lock()
            .expect("jobs")
            .query_row(
                "SELECT video FROM renders WHERE service=? AND id=? AND state='success'",
                params![service, id],
                |r| r.get(0),
            )
            .optional()?)
    }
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
        db.finish("one", "success", Some(b"data"))?;
        db.start("a", "two")?;
        drop(db);
        let db = Jobs::open(&path)?;
        assert_eq!(db.list("a", Some("two"))?[0].state, "interrupted");
        assert!(db.video("b", "one")?.is_none());
        assert_eq!(db.video("a", "one")?.unwrap(), b"data");
        Ok(())
    }
}
