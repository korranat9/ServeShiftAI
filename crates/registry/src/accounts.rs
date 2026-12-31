//! Local identities and independent, revocable key scopes.
mod operations;
use anyhow::{Result, ensure};
pub use operations::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub struct Identity {
    pub name: String,
    pub uid: String,
    pub role: String,
    pub scope: String,
    pub services: Option<Vec<String>>,
}
impl Identity {
    pub fn allows(&self, id: &str) -> bool {
        self.services
            .as_ref()
            .is_none_or(|v| v.iter().any(|s| s == id))
    }
    pub fn partition(&self, id: &str) -> String {
        if self.uid.is_empty() {
            id.to_owned()
        } else {
            format!("{}:{id}", self.uid)
        }
    }
}

#[derive(Clone)]
pub struct Accounts(Arc<Mutex<Connection>>);
impl Accounts {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch("PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS initial_setup(id INTEGER PRIMARY KEY CHECK(id=1));
CREATE TABLE IF NOT EXISTS people(name TEXT PRIMARY KEY, role TEXT NOT NULL, enabled INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS access_keys(id TEXT PRIMARY KEY, owner TEXT NOT NULL REFERENCES people(name) ON DELETE CASCADE, scope TEXT NOT NULL, digest BLOB UNIQUE NOT NULL, issued INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS identities(
 name TEXT PRIMARY KEY REFERENCES people(name) ON DELETE CASCADE,
 uid TEXT UNIQUE NOT NULL DEFAULT (lower(hex(randomblob(16)))),
 grants TEXT, settings TEXT NOT NULL DEFAULT '{}');
INSERT OR IGNORE INTO identities(name) SELECT name FROM people;
CREATE TRIGGER IF NOT EXISTS identity_created AFTER INSERT ON people
BEGIN INSERT INTO identities(name,grants) VALUES(new.name,'[]'); END;
CREATE TABLE IF NOT EXISTS daily_usage(
 uid TEXT NOT NULL REFERENCES identities(uid) ON DELETE CASCADE,
 service TEXT NOT NULL, day TEXT NOT NULL, requests INTEGER NOT NULL,
 PRIMARY KEY(uid,service,day));
CREATE TABLE IF NOT EXISTS sessions(
 digest BLOB PRIMARY KEY, uid TEXT NOT NULL REFERENCES identities(uid) ON DELETE CASCADE, expires INTEGER NOT NULL);
CREATE TRIGGER IF NOT EXISTS invalidate_session AFTER UPDATE ON people
BEGIN DELETE FROM sessions WHERE uid=(SELECT uid FROM identities WHERE name=new.name); END;
DELETE FROM sessions WHERE expires<=unixepoch();")?;
        operations::init(&db)?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }
    pub fn record_admission(&self, uid: &str, service: &str) -> Result<()> {
        self.0.lock().unwrap().execute(
            "INSERT INTO daily_usage VALUES(?,?,date('now'),1)
             ON CONFLICT(uid,service,day) DO UPDATE SET requests=requests+1",
            params![uid, service],
        )?;
        Ok(())
    }

    pub fn usage(&self) -> Result<Value> {
        let conn = self.0.lock().unwrap();
        let mut query = conn.prepare(
            "SELECT name,service,sum(CASE WHEN day=date('now') THEN requests ELSE 0 END),sum(requests)
             FROM daily_usage JOIN identities USING(uid)
             WHERE day BETWEEN date('now','-29 days') AND date('now')
             GROUP BY name,service ORDER BY 4 DESC,name,service")?;
        let rows = query
            .query_map([], |row| {
                Ok(json!({
                    "name":row.get::<_,String>(0)?, "service":row.get::<_,String>(1)?,
                    "today":row.get::<_,i64>(2)?, "month":row.get::<_,i64>(3)?
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Value::Array(rows))
    }

    fn validate_name(name: &str) -> Result<()> {
        ensure!(
            (1..=48).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)),
            "invalid name"
        );
        Ok(())
    }
    pub fn pending(&self) -> Result<bool> {
        Ok(self.0.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM initial_setup) AND NOT EXISTS(SELECT 1 FROM people)",
            [],
            |r| r.get(0),
        )?)
    }
    pub fn has_owner(&self) -> Result<bool> {
        Ok(self.0.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM people WHERE role='owner')",
            [],
            |r| r.get(0),
        )?)
    }
    pub fn seal(&self) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .execute("DELETE FROM initial_setup", [])?;
        Ok(())
    }
    /// Claim only a new, explicitly marked registry or an authenticated legacy installation.
    pub fn bootstrap(&self, name: &str, hash: &str, digest: &[u8], legacy: bool) -> Result<()> {
        Self::validate_name(name)?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction()?;
        let changed = tx.execute(
            "INSERT INTO people(name,role,enabled)
          SELECT ?1,'owner',1 WHERE NOT EXISTS(SELECT 1 FROM people WHERE role='owner')
          AND (?2 OR (EXISTS(SELECT 1 FROM initial_setup) AND NOT EXISTS(SELECT 1 FROM people)))",
            params![name, legacy],
        )?;
        ensure!(changed == 1, "setup closed");
        tx.execute(
            "UPDATE identities SET settings=? WHERE name=?",
            params![json!({"password":hash}).to_string(), name],
        )?;
        tx.execute(
            "INSERT INTO sessions SELECT ?,uid,unixepoch()+28800 FROM identities WHERE name=?",
            params![digest, name],
        )?;
        tx.execute("DELETE FROM initial_setup", [])?;
        tx.commit()?;
        Ok(())
    }
    pub fn lookup(&self, digest: &[u8]) -> Result<Option<Identity>> {
        let db = self.0.lock().unwrap();
        let row=db.query_row(
 "SELECT name,uid,role,scope,grants FROM people JOIN identities USING(name)
 JOIN (SELECT owner,scope FROM access_keys WHERE digest=?1
 UNION ALL SELECT name,'session' FROM sessions JOIN identities USING(uid) WHERE digest=?1 AND expires>unixepoch()) ON name=owner
 WHERE enabled AND (scope!='console' OR json_extract(settings,'$.password') IS NULL)",[digest],|r|Ok((r.get(0)?,r.get(1)?,r.get::<_,String>(2)?,r.get(3)?,r.get::<_,Option<String>>(4)?))).optional()?;
        let Some((name, uid, role, scope, grants)) = row else {
            return Ok(None);
        };
        let services = if matches!(role.as_str(), "admin" | "owner") {
            None
        } else {
            grants.map(|v| serde_json::from_str(&v)).transpose()?
        };
        Ok(Some(Identity {
            name,
            uid,
            role,
            scope,
            services,
        }))
    }
    pub fn policy(&self, name: &str, services: Option<Vec<String>>) -> Result<()> {
        let db = self.0.lock().unwrap();
        ensure!(db.execute("UPDATE identities SET grants=? WHERE name=? AND name IN (SELECT name FROM people WHERE role NOT IN ('admin','owner'))",params![services.map(|v|json!(v).to_string()),name])?==1,"invalid policy");
        Ok(())
    }
    pub fn security(&self, name: &str) -> Result<(String, String)> {
        let db = self.0.lock().unwrap();
        Ok(db.query_row(
            "SELECT uid,settings FROM identities JOIN people USING(name) WHERE name=? AND enabled",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
    pub fn commit_security(
        &self,
        uid: &str,
        old: &str,
        new: &str,
        reset: bool,
        session: Option<&[u8]>,
    ) -> Result<()> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction()?;
        ensure!(tx.execute("UPDATE identities SET settings=?1 WHERE uid=?2 AND settings=?3 AND name IN (SELECT name FROM people WHERE enabled)",params![new,uid,old])?==1,"stale security settings");
        tx.execute("DELETE FROM sessions WHERE expires<=unixepoch()", [])?;
        if reset {
            tx.execute("DELETE FROM sessions WHERE uid=?", [uid])?;
            tx.execute("DELETE FROM access_keys WHERE owner=(SELECT name FROM identities WHERE uid=?) AND scope='console'",[uid])?;
        }
        if let Some(hash) = session {
            tx.execute(
                "INSERT INTO sessions VALUES(?,?,unixepoch()+28800)",
                params![hash, uid],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn logout(&self, digest: &[u8]) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .execute("DELETE FROM sessions WHERE digest=?", [digest])?;
        Ok(())
    }
    pub fn revoke_own(&self, uid: &str, id: &str) -> Result<()> {
        ensure!(self.0.lock().unwrap().execute("DELETE FROM access_keys WHERE owner=(SELECT name FROM identities WHERE uid=?) AND id=? AND scope='api'",params![uid,id])?==1,"missing key");
        Ok(())
    }
    pub fn list(&self) -> Result<Value> {
        let db = self.0.lock().unwrap();
        let mut users = db.prepare("SELECT name,role,enabled,grants,json_extract(settings,'$.password') IS NOT NULL FROM people JOIN identities USING(name) ORDER BY name")?;
        let mut keys =
            db.prepare("SELECT id,owner,scope,issued FROM access_keys ORDER BY issued")?;
        let users = users
            .query_map([], |r| {
                Ok(json!({
                    "name":r.get::<_,String>(0)?,
                    "role":r.get::<_,String>(1)?,
                    "enabled":r.get::<_,bool>(2)?, "services":r.get::<_,Option<String>>(3)?.and_then(|v|serde_json::from_str::<Value>(&v).ok()),"has_password":r.get::<_,bool>(4)?
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let keys = keys
            .query_map([], |r| {
                Ok(json!({
                    "id":r.get::<_,String>(0)?,
                    "owner":r.get::<_,String>(1)?,
                    "scope":r.get::<_,String>(2)?,
                    "issued":r.get::<_,i64>(3)?
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"users":users,"keys":keys}))
    }
    pub fn change(&self, action: &str, name: &str, role: &str, enabled: bool) -> Result<()> {
        Self::validate_name(name)?;
        ensure!(
            matches!(role, "client" | "viewer" | "operator" | "admin"),
            "invalid role"
        );
        let db = self.0.lock().unwrap();
        let n = match action {
            "create" => db.execute(
                "INSERT INTO people VALUES(?,?,?)",
                params![name, role, enabled],
            )?,
            "update" => db.execute(
                "UPDATE people SET role=?2,enabled=?3 WHERE name=?1 AND role!='owner'",
                params![name, role, enabled],
            )?,
            "delete" => db.execute("DELETE FROM people WHERE name=? AND role!='owner'", [name])?,
            "revoke" => db.execute("DELETE FROM access_keys WHERE id=?", [name])?,
            _ => 0,
        };
        ensure!(n == 1, "invalid action");
        Ok(())
    }
    pub fn issue(&self, owner: &str, id: &str, scope: &str, digest: &[u8]) -> Result<()> {
        let db = self.0.lock().unwrap();
        let count = db.execute(
            "INSERT INTO access_keys SELECT ?1,name,?2,?3,unixepoch()
             FROM people WHERE name=?4 AND enabled AND
             ((?2='api' AND role!='viewer') OR (?2='console' AND role!='client' AND name IN (SELECT name FROM identities WHERE json_extract(settings,'$.password') IS NULL)))",
            params![id, scope, digest, owner],
        )?;
        ensure!(count == 1, "invalid scope");
        Ok(())
    }
}
