use super::*;

impl Store {
    pub fn idle_commands(&self) -> Result<Profiles> {
        let mut query = self.db.prepare("SELECT id,profile FROM idle_commands")?;
        let mut profiles = Profiles::new();
        for row in query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, data) = row?;
            let mut profile: Profile = serde_json::from_str(&data)?;
            profile.saved_command = true;
            ensure!(profile.port == 0, "idle commands must not expose a port");
            profiles.insert(id, profile);
        }
        Ok(profiles)
    }

    pub fn write_command(&self, id: &str, profile: Option<&Profile>, revision: u64) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        ensure!(
            tx.execute(
                "UPDATE catalog SET revision=revision+1 WHERE singleton=1 AND revision=?",
                [revision]
            )? == 1,
            "stale catalog"
        );
        if let Some(p) = profile {
            tx.execute(
                "INSERT OR REPLACE INTO idle_commands VALUES(?,?)",
                rusqlite::params![id, serde_json::to_string(p)?],
            )?;
        } else {
            tx.execute("DELETE FROM idle_commands WHERE id=?", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn cooldowns(&self) -> Result<BTreeMap<String, u64>> {
        let mut query = self.db.prepare("SELECT gpu,until_s FROM idle_cooldowns")?;
        Ok(query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn cool(&self, gpu: &str, until: u64) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO idle_cooldowns VALUES(?,?)",
            rusqlite::params![gpu, until],
        )?;
        Ok(())
    }
}
