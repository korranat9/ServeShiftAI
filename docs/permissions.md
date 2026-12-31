# Permissions, hardening and process supervision

ServeShiftAI runs as an unprivileged loopback daemon. Treat launch profiles,
workflow templates and token files as security-critical local configuration.

For a private installation, the [sample environment file](../packaging/serveshiftai.env.example) can remain comments only. Systemd still checks that the file exists. Set a recovery credential before starting on shared machines. See [first-run setup and upgrades](adr/0011-first-run.md).

## Filesystem ownership and modes

| Path | Owner | Mode | Purpose |
| --- | --- | --- | --- |
| `/usr/local/bin/serveshiftai` | `root:root` | `0755` | Release binary |
| `/etc/serveshiftai/` | `root:serveshiftai` | `0750` | Trusted operator configuration directory |
| `/etc/serveshiftai/profiles.json` | `root:serveshiftai` | `0640` | Approved executables and fixed arguments (read-only to daemon) |
| `/etc/serveshiftai/workflows.json` | `root:serveshiftai` | `0640` | Approved ComfyUI workflow specs (read-only to daemon) |
| `/etc/serveshiftai/tokens.env` | `root:serveshiftai` | `0640` | Optional distinct `SERVESHIFTAI_ADMIN_TOKEN` and `SERVESHIFTAI_API_TOKEN` |
| `/var/lib/serveshiftai/` | `serveshiftai:serveshiftai` | `0700` | Private SQLite registry, lock file and bounded render archive |

Never make `profiles.json`, `workflows.json` or the `serveshiftai` binary
writable by the service account. Generate separate 256-bit tokens with
`openssl rand -hex 32` and keep `UMask=0077` so SQLite files and child working
directories stay private.

## System service (`systemd`)

Use [serveshiftai.service](../packaging/serveshiftai.service) on dedicated
Linux hosts:

```sh
sudo useradd --system --home-dir /var/lib/serveshiftai --create-home \
  --shell /usr/sbin/nologin serveshiftai
sudo install -d -m 0750 -o root -g serveshiftai /etc/serveshiftai
sudo install -d -m 0700 -o serveshiftai -g serveshiftai /var/lib/serveshiftai
sudo install -m 0755 bin/serveshiftai /usr/local/bin/serveshiftai
sudo install -m 0644 packaging/serveshiftai.service /etc/systemd/system/serveshiftai.service
# Create /etc/serveshiftai/tokens.env (0640 root:serveshiftai) and profiles.json first.
sudo systemctl daemon-reload
sudo systemctl enable --now serveshiftai.service
```

If NVIDIA device nodes (`/dev/nvidia*`) require group membership on your
distribution, uncomment `SupplementaryGroups=video render` in the unit file.
If managed profiles execute from a dedicated read-only tree (for example
`/opt/models`), grant read-only traversal or add `ReadOnlyPaths=/opt/models` as
needed while keeping `ProtectSystem=strict` and `ProtectHome=yes`.

## Workstation user service (`systemd --user`)

On single-user workstations where models live under your home directory, use
[serveshiftai-user.service](../packaging/serveshiftai-user.service):

```sh
umask 077
mkdir -p ~/.local/bin ~/.local/share/serveshiftai ~/.config/serveshiftai ~/.config/systemd/user
install -m 0755 bin/serveshiftai ~/.local/bin/serveshiftai
install -m 0644 packaging/serveshiftai-user.service ~/.config/systemd/user/serveshiftai.service
# Create ~/.config/serveshiftai/tokens.env (chmod 600) and profiles.json (chmod 600).
systemctl --user daemon-reload
systemctl --user enable --now serveshiftai.service
```

To allow automatic startup after a host reboot before interactive login, enable
lingering once: `sudo loginctl enable-linger "$USER"`.

## Why `systemd` supervision matters for descendants and reboots

ServeShiftAI uses `/usr/bin/setpriv --pdeathsig TERM` and an inherited registry
lock on Linux ([ADR 0004](adr/0004-idle-workers.md)). That protects direct
foreground children, but an uncooperative engine that double-forks or spawns
detached worker processes can leave grandchildren behind after an abrupt crash.

Running ServeShiftAI inside a `systemd` unit with `KillMode=control-group`
places the daemon and every descendant it spawns into one Linux cgroup:

- Stopping or restarting the unit terminates the entire process tree, including
  detached grandchildren (`tests/supervisor_recovery.py`).
- After a physical host reboot, the kernel releases all locks and GPU contexts,
  `systemd` starts the daemon cleanly, incomplete renders in SQLite transition
  to `interrupted` without replay, and live telemetry is sampled before any
  idle worker resumes.

## Remote access

ServeShiftAI binds exclusively to `127.0.0.1`. Never expose the administrative
API directly on a public interface. For remote workstations, use SSH local port
forwarding (`ssh -L 8484:127.0.0.1:8484 host`) or an authenticated private
tunnel (for example WireGuard or Tailscale) and keep separate administrator and
inference credentials.

For existing single-user installations see [persistent operation, updates
and restoration](adr/0012-persistent-installations.md).
