use super::*;

pub(super) fn valid(c: &Catalog, commands: &Profiles) -> bool {
    c.services.iter().all(|s| {
        !commands.contains_key(&s.id)
            || (s.backend == registry::Backend::Process
                && s.idle
                    .as_ref()
                    .is_some_and(|p| p.preemptible && p.thermal.is_some()))
    })
}

impl Scheduler {
    pub fn enable_commands(&self) {
        self.inner.lock().expect("scheduler").allow_commands = true;
    }
    pub fn commands_enabled(&self) -> bool {
        self.inner.lock().expect("scheduler").allow_commands
    }
    pub fn commands(&self) -> Result<(u64, Profiles), Failure> {
        let a = self.inner.lock().expect("scheduler");
        if !a.allow_commands {
            return Err(Failure::Invalid);
        }
        Ok((a.catalog.revision, a.commands.clone()))
    }
    pub fn write_command(
        &self,
        id: &str,
        profile: Option<registry::Profile>,
        revision: u64,
    ) -> Result<(), Failure> {
        let mut a = self.inner.lock().expect("scheduler");
        if !a.allow_commands
            || a.closing
            || id.is_empty()
            || id.len() > 48
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Failure::Invalid);
        }
        let known = a.commands.contains_key(id);
        if revision != a.catalog.revision
            || (!known && (a.profiles.contains_key(id) || a.entries.contains_key(id)))
            || a.entries
                .get(id)
                .is_some_and(|e| profile.is_none() || e.spec.enabled || e.reserved())
        {
            return Err(Failure::Conflict);
        }
        let mut profiles = a.profiles.clone();
        let mut profile = profile;
        if let Some(p) = &mut profile {
            use std::os::unix::fs::PermissionsExt;
            if !p
                .executable
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                || p.work_dir.as_ref().is_some_and(|d| !d.is_dir())
                || p.args.iter().any(|v| v.contains(['\r', '\n']))
            {
                return Err(Failure::Invalid);
            }
            p.saved_command = true;
            if p.port != 0 || (!known && a.commands.len() >= registry::MAX_SERVICES) {
                return Err(Failure::Invalid);
            }
            profiles.insert(id.into(), p.clone());
        } else if known {
            profiles.remove(id);
        } else {
            return Err(Failure::Unknown);
        }
        registry::validate(&a.catalog, &profiles, a.capacity, a.listen)
            .map_err(|_| Failure::Invalid)?;
        a.store
            .write_command(id, profile.as_ref(), revision)
            .map_err(|_| Failure::Storage)?;
        a.catalog.revision += 1;
        a.profiles = profiles;
        if let Some(p) = profile {
            a.commands.insert(id.into(), p);
        } else {
            a.commands.remove(id);
        }
        Ok(())
    }
}
