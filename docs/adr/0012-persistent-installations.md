# 0012 · Persistent installations and recovery

A user service owns the gateway, independent of the SSH connection. Use this
layout for an existing installation with one enabled owner. The gateway binds
to loopback. Remote clients use SSH forwarding with the configured browser
port. Direct LAN exposure and remote passkey origins are outside this setup.

## Migrate a trusted installation

1. Verify owner sign-in and provision personal API keys for clients. The unit
   unsets both legacy tokens. Keep recovery credentials offline.
2. Drain requests and stop the old gateway before copying its final state.
   Keep the original installation until the new one has been verified.
3. In a private directory at `~/.local/share/serveshiftai`, create
   `releases/<version>/serveshiftai` from the verified Linux build. Link
   `current` to that release directory. Put the two scripts from `scripts/`
   named `snapshot.py` and `activate_release.sh` alongside `current`.
4. Create a private `state` directory with the SQLite database (use SQLite
   online backup to include WAL data) as `registry.sqlite`, plus
   `profiles.json`, `packages.json` and `workflows.json`. The empty defaults
   for those JSON files are respectively `{}`, `[]` and `{}`. Check absolute
   executable and model paths and any worker dependencies on the old working
   directory. Preserve the external model trees and runtimes separately.
5. Copy `packaging/serveshiftai-persistent.service` as
   `~/.config/systemd/user/serveshiftai.service` and both backup units under
   their original names. Match the gateway port, browser port and slot count
   to the existing installation. Use private directories (0700), configuration
   files (0600) and executable files (0700).

Run as the installation user after reviewing the units.

```sh
loginctl enable-linger "$USER"
systemctl --user daemon-reload
systemctl --user enable --now serveshiftai.service serveshiftai-backup.timer
systemctl --user start serveshiftai-backup.service
systemctl --user status serveshiftai.service serveshiftai-backup.timer
curl -fsS http://127.0.0.1:8484/health
```

Linger keeps the user's service manager running after logout and starts it
at boot. Check other enabled user units before choosing this account.
For remote access use `ssh -NT -L 127.0.0.1:8484:127.0.0.1:8484 host`
and open `http://localhost:8484`. Keep SSH host verification enabled.

## Backups, restore and updates

From the installation directory, run `python3 snapshot.py backup state backups`.
A snapshot contains accounts, grants, password hashes, MFA material, API key
digests, usage, archived media and configuration. Sessions are cleared.
Treat it as confidential. Copy snapshots to encrypted off-host storage.
Manifest hashes detect corruption only. Do not restore untrusted snapshots.
Freeze profile edits during a backup. The daily job fails instead of deleting
old snapshots when estimated snapshot storage exceeds 16 GiB or free space
would drop below 1 GiB. Monitor the backup unit and archive older snapshots.

Use `python3 snapshot.py restore backups/<timestamp> recovered` with a new
destination. Verify configuration, model paths and previously revoked keys
before switching. Stop the gateway, rename the current state directory to an
unused fallback name, then rename the recovered directory to `state`.
Start the unit and verify health, login and service permissions.

For compatible upgrades, stage a trusted release in a new version directory,
drain requests and run `./activate_release.sh <version> 8484`. This snapshots
state first, switches the release link and restarts the unit. A failed health
check triggers binary rollback. Schema changes may require manual state
recovery. This script never downloads or executes remote installation scripts.
