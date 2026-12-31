//! Persistent account limits, host samples and shared operator alerts.
use super::*;
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch("
 CREATE TABLE IF NOT EXISTS policy(uid TEXT PRIMARY KEY REFERENCES identities(uid) ON DELETE CASCADE,
 daily INTEGER, rpm INTEGER, today INTEGER DEFAULT 0, day INTEGER DEFAULT 0);
 CREATE TABLE IF NOT EXISTS bursts(uid TEXT REFERENCES policy(uid) ON DELETE CASCADE, ts INTEGER, n INTEGER, PRIMARY KEY(uid,ts));
 CREATE TABLE IF NOT EXISTS gpu_samples(ts INTEGER,id TEXT,name TEXT,load REAL,vram REAL,temp REAL,watts REAL,PRIMARY KEY(ts,id));
 CREATE TABLE IF NOT EXISTS alert_rules(id INTEGER PRIMARY KEY,settings TEXT);
 CREATE TABLE IF NOT EXISTS incidents(id INTEGER PRIMARY KEY AUTOINCREMENT,ts INTEGER,message TEXT,seen INTEGER DEFAULT 0);
 CREATE INDEX IF NOT EXISTS incidents_lookup ON incidents(message,ts);")?;
    Ok(())
}

#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub temperature: u16,
    pub vram: u16,
    pub errors: bool,
    pub denials: bool,
}

fn rules(db: &Connection) -> Result<Rules> {
    let raw: Option<String> = db
        .query_row("SELECT settings FROM alert_rules WHERE id=1", [], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(match raw {
        Some(s) => serde_json::from_str(&s)?,
        None => Rules::default(),
    })
}
fn alert(tx: &Transaction, msg: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO incidents(ts,message) SELECT unixepoch(),?1 WHERE NOT EXISTS
 (SELECT 1 FROM incidents WHERE message=?1 AND ts>unixepoch()-900)",
        [msg],
    )?;
    tx.execute(
        "DELETE FROM incidents WHERE id<=(SELECT max(id)-200 FROM incidents)",
        [],
    )?;
    Ok(())
}
pub struct Sample {
    pub id: String,
    pub name: String,
    pub load: Option<u8>,
    pub vram: f64,
    pub temp: Option<i16>,
    pub watts: Option<f32>,
}
impl Accounts {
    pub fn limits(&self) -> Result<Value> {
        let db = self.0.lock().unwrap();
        let mut q=db.prepare("SELECT name,coalesce(daily,0),coalesce(rpm,0),CASE WHEN day=unixepoch()/86400 THEN today ELSE 0 END,
 (SELECT coalesce(sum(n),0) FROM bursts b WHERE b.uid=i.uid AND ts>unixepoch()-60)
 FROM identities i LEFT JOIN policy USING(uid) ORDER BY name")?;
        let rows=q.query_map([],|r|Ok(json!({"name":r.get::<_,String>(0)?,"daily":r.get::<_,u32>(1)?,"rpm":r.get::<_,u32>(2)?,"used":r.get::<_,u64>(3)?,"recent":r.get::<_,u64>(4)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!(rows))
    }
    pub fn set_limits(&self, name: &str, daily: u32, rpm: u32) -> Result<()> {
        ensure!(daily <= 10000000 && rpm <= 60000, "invalid limits");
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction()?;
        let uid: String = tx.query_row("SELECT uid FROM identities WHERE name=?", [name], |r| {
            r.get(0)
        })?;
        if daily == 0 && rpm == 0 {
            tx.execute("DELETE FROM policy WHERE uid=?", [uid])?;
        } else {
            tx.execute("INSERT INTO policy(uid,daily,rpm) VALUES(?,?,?) ON CONFLICT(uid) DO UPDATE SET daily=excluded.daily,rpm=excluded.rpm",params![uid,daily,rpm])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn reserve_request(&self, uid: &str) -> Result<Option<&'static str>> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction()?;
        let Some((daily,rpm,used,now))=tx.query_row("SELECT daily,rpm,CASE WHEN day=unixepoch()/86400 THEN today ELSE 0 END,unixepoch() FROM policy WHERE uid=?",[uid],|r|Ok((r.get::<_,u64>(0)?,r.get::<_,u64>(1)?,r.get::<_,u64>(2)?,r.get::<_,i64>(3)?))).optional()? else{return Ok(None)};
        let recent: u64 = tx.query_row(
            "SELECT coalesce(sum(n),0) FROM bursts WHERE uid=? AND ts>?",
            params![uid, now - 60],
            |r| r.get(0),
        )?;
        let reason = if daily > 0 && used >= daily {
            Some("daily_quota_exceeded")
        } else if rpm > 0 && recent >= rpm {
            Some("rate_limit_exceeded")
        } else {
            None
        };
        if let Some(kind) = reason {
            if rules(&tx)?.denials {
                let name: String =
                    tx.query_row("SELECT name FROM identities WHERE uid=?", [uid], |r| {
                        r.get(0)
                    })?;
                alert(&tx, &format!("{name} · {}", kind.replace('_', " ")))?;
            }
        } else {
            tx.execute(
                "UPDATE policy SET day=?,today=? WHERE uid=?",
                params![now / 86400, used + 1, uid],
            )?;
            tx.execute(
                "DELETE FROM bursts WHERE uid=? AND ts<=?",
                params![uid, now - 60],
            )?;
            tx.execute(
                "INSERT INTO bursts VALUES(?,?,1) ON CONFLICT(uid,ts) DO UPDATE SET n=n+1",
                params![uid, now],
            )?;
        }
        tx.commit()?;
        Ok(reason)
    }
    pub fn sample(&self, gpus: Vec<Sample>, errors: Vec<String>) -> Result<()> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction()?;
        let config = rules(&tx)?;
        tx.execute("DELETE FROM gpu_samples WHERE ts<unixepoch()-604800", [])?;
        for g in gpus {
            tx.execute(
                "INSERT OR REPLACE INTO gpu_samples VALUES(unixepoch()/30*30,?,?,?,?,?,?)",
                params![g.id, g.name, g.load, g.vram, g.temp, g.watts],
            )?;
            let label = format!(
                "{} · {}",
                g.name,
                g.id.chars()
                    .rev()
                    .take(6)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            );
            if config.temperature > 0
                && g.temp
                    .is_some_and(|t| i32::from(t) >= i32::from(config.temperature))
            {
                alert(&tx, &format!("{label} reached {} °C", config.temperature))?;
            }
            if config.vram > 0 && g.vram >= f64::from(config.vram) {
                alert(&tx, &format!("{label} reached {}% VRAM", config.vram))?;
            }
        }
        if config.errors {
            for id in errors {
                alert(&tx, &format!("Service error · {id}"))?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn history(&self, hours: u32) -> Result<Value> {
        let step = match hours {
            1 => 30,
            24 => 300,
            168 => 1800,
            _ => anyhow::bail!("invalid range"),
        };
        let db = self.0.lock().unwrap();
        let mut q=db.prepare("SELECT ts/?1*?1 AS bucket,id,max(name),round(avg(load),1),round(avg(vram),1),max(temp),round(avg(watts),1) FROM gpu_samples WHERE ts>=unixepoch()-?2 GROUP BY bucket,id ORDER BY bucket,id")?;
        let rows = q
            .query_map(params![step, hours * 3600], |r| {
                Ok(json!([
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                    r.get::<_, Option<f64>>(4)?,
                    r.get::<_, Option<f64>>(5)?,
                    r.get::<_, Option<f64>>(6)?
                ]))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(
            json!({"step":step,"points":rows,"now":db.query_row("SELECT unixepoch()",[],|r|r.get::<_,i64>(0))?}),
        )
    }
    pub fn set_rules(&self, r: Rules) -> Result<()> {
        ensure!(r.vram <= 100 && r.temperature <= 120, "invalid threshold");
        self.0.lock().unwrap().execute(
            "INSERT OR REPLACE INTO alert_rules VALUES(1,?)",
            [serde_json::to_string(&r)?],
        )?;
        Ok(())
    }
    pub fn alerts(&self) -> Result<Value> {
        let db = self.0.lock().unwrap();
        let mut q = db.prepare("SELECT id,ts,message,seen FROM incidents ORDER BY id DESC")?;
        let rows=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"ts":r.get::<_,i64>(1)?,"message":r.get::<_,String>(2)?,"seen":r.get::<_,bool>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"rules":rules(&db)?,"events":rows}))
    }
    pub fn acknowledge(&self, through: i64) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .execute("UPDATE incidents SET seen=1 WHERE id<=?", [through])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_and_alerts_survive_restart() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("registry.sqlite");
        let db = Accounts::open(&path)?;
        db.set_rules(Rules {
            temperature: 75,
            vram: 95,
            errors: true,
            denials: false,
        })?;
        for _ in 0..2 {
            db.sample(
                vec![Sample {
                    id: "gpu-a".into(),
                    name: "Example".into(),
                    load: None,
                    vram: 96.,
                    temp: Some(78),
                    watts: Some(126.),
                }],
                vec!["model".into()],
            )?;
        }
        drop(db);
        let db = Accounts::open(&path)?;
        for hours in [1, 24, 168] {
            let data = db.history(hours)?;
            let last = data["points"].as_array().unwrap().last().unwrap();
            assert_eq!(last[1], "gpu-a");
            assert_eq!(last[3], Value::Null);
            assert_eq!(last[5], 78.);
        }
        assert_eq!(db.alerts()?["events"].as_array().unwrap().len(), 3);
        db.0.lock()
            .unwrap()
            .execute("DELETE FROM gpu_samples", [])?;
        db.0.lock().unwrap().execute(
            "INSERT INTO gpu_samples(ts,id,name) VALUES(1,'old','gpu')",
            [],
        )?;
        db.sample(vec![], vec![])?;
        assert_eq!(
            db.0.lock()
                .unwrap()
                .query_row("SELECT count(*) FROM gpu_samples", [], |r| r
                    .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
    #[test]
    fn limit_windows_expire() -> Result<()> {
        let db = Accounts::open(Path::new(":memory:"))?;
        db.0.lock()
            .unwrap()
            .execute("INSERT INTO people VALUES('test','client',1)", [])?;
        db.set_limits("test", 2, 1)?;
        let uid: String =
            db.0.lock()
                .unwrap()
                .query_row("SELECT uid FROM identities", [], |r| r.get(0))?;
        assert_eq!(db.reserve_request(&uid)?, None);
        assert_eq!(db.reserve_request(&uid)?, Some("rate_limit_exceeded"));
        db.0.lock()
            .unwrap()
            .execute("UPDATE bursts SET ts=unixepoch()-60", [])?;
        assert_eq!(db.reserve_request(&uid)?, None);
        assert_eq!(db.reserve_request(&uid)?, Some("daily_quota_exceeded"));
        db.0.lock()
            .unwrap()
            .execute_batch("UPDATE bursts SET ts=ts-120;UPDATE policy SET day=day-1;")?;
        assert_eq!(db.reserve_request(&uid)?, None);
        Ok(())
    }
}
