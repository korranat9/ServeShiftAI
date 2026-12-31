//! Local identities and independent, revocable key scopes.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Accounts(Arc<Mutex<Connection>>);
impl Accounts {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch("PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS people(name TEXT PRIMARY KEY, role TEXT NOT NULL, enabled INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS access_keys(id TEXT PRIMARY KEY, owner TEXT NOT NULL REFERENCES people(name) ON DELETE CASCADE, scope TEXT NOT NULL, digest BLOB UNIQUE NOT NULL, issued INTEGER NOT NULL);")?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }
    pub fn lookup(&self, digest: &[u8]) -> Result<Option<(String, String)>> {
        let db = self.0.lock().unwrap();
        Ok(db
            .query_row(
                "SELECT role,scope FROM people JOIN access_keys ON name=owner
             WHERE enabled=1 AND digest=?",
                [digest],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }
    pub fn list(&self) -> Result<Value> {
        let db = self.0.lock().unwrap();
        let mut users = db.prepare("SELECT name,role,enabled FROM people ORDER BY name")?;
        let mut keys =
            db.prepare("SELECT id,owner,scope,issued FROM access_keys ORDER BY issued")?;
        let users = users
            .query_map([], |r| {
                Ok(json!({
                    "name":r.get::<_,String>(0)?,
                    "role":r.get::<_,String>(1)?,
                    "enabled":r.get::<_,bool>(2)?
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
        ensure!(
            (1..=48).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)),
            "invalid name"
        );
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
                "UPDATE people SET role=?2,enabled=?3 WHERE name=?1",
                params![name, role, enabled],
            )?,
            "delete" => db.execute("DELETE FROM people WHERE name=?", [name])?,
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
             ((?2='api' AND role!='viewer') OR (?2='console' AND role!='client'))",
            params![id, scope, digest, owner],
        )?;
        ensure!(count == 1, "invalid scope");
        Ok(())
    }
}
