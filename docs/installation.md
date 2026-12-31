# Install ServeShiftAI 1.0

[Release downloads](https://github.com/korranat9/ServeShiftAI/releases/tag/v1.0.0) · [35-second dashboard tour](https://github.com/korranat9/ServeShiftAI/releases/download/v1.0.0/ServeShiftAI-1.0-tour.mp4)

## Start here

Use a trusted single-user machine with Python 3.10 or newer. The Linux
x86-64 package targets glibc 2.39 or newer with a running systemd user
manager. The Apple Silicon macOS package uses a foreground launcher.
No GPU, account with a cloud provider or model download is required for demo
mode. Never run the installer with sudo.

From a new directory, run the following command to download the installer
from the official release and start the wizard. For a manual review, run
the download and Python commands separately.

```sh
curl -fL --proto '=https' --proto-redir '=https' https://github.com/korranat9/ServeShiftAI/releases/download/v1.0.0/install.py -o install.py && python3 install.py --download
```

The wizard selects a native archive, checks its SHA-256 against the release
manifest and asks for a local port, scheduling slots and optional simulated
chat. The manifest shares the release's trust boundary. If you already
verified and extracted an archive, run `python3 scripts/install.py` from
its root. Add `--yes --demo` to accept defaults with simulated chat, or
`--foreground` to use a launcher on Linux. An existing installation is
never overwritten. An incompatible host can build from source using
`cargo build --release --locked`.

On Linux the wizard enables a private user service and daily backup timer.
Run `loginctl enable-linger` if this user's services should run before
login. On macOS or in foreground mode run the generated launcher:

```sh
"$HOME/.local/share/serveshiftai/start.command"
```

Complete setup immediately at [localhost](http://localhost:8484) using your
chosen port. Choose an admin name and at least 12 password characters.
For remote access use SSH local forwarding, e.g.
`ssh -NT -L 127.0.0.1:8484:127.0.0.1:8484 host`. Keep the browser port
consistent for passkeys. No public or LAN listener is installed.

## First request

1. Select **Services** and open **API** for the simulated assistant.
2. Press **Try it out** and inspect the synthetic response.
3. Open **Settings**, search for **logs** and filter for `chat`.
4. Choose **Security & API keys** to manage your personal credentials.
   Dashboard requests already use your session.

Bring your own model and runtime. Register a loopback endpoint or configure
a trusted foreground profile. A package download alone does not configure
an inference engine.

## Maintain a Linux installation

Only a signed-in owner session can open the **System** tools in Settings.
**System logs** searches the most recent 300 gateway actions and HTTP
errors in memory. These events reset on restart. For daemon diagnostics
use `journalctl --user -u serveshiftai.service` locally.

**Backups** lists local snapshots and can create one immediately. Restore
replaces the registry, accounts, grants, keys, archived media and approved
configuration. It signs out every user and may reinstate previously revoked
credentials. Review credentials after recovery. Model directories and
runtimes must remain in their original locations. Protect backup storage
and keep encrypted copies off the host. A copy on the same disk cannot
recover a lost disk.

**Updates** checks the latest stable GitHub release only on request.
Installation verifies the Linux archive and stages the gateway binary.
Stop workloads first. Activation creates a recovery snapshot, restarts
the user service and tries the previous binary after a failed health
check. Schema rollback can require manual recovery. Read release notes
for changes to host helpers, which are installed separately. Foreground
users can follow the official release link to update manually.

For upgrades from older managed deployments, copy the release's
`scripts/maintenance.py`, `scripts/snapshot.py` and
`scripts/activate_release.sh` into `~/.local/share/serveshiftai/`.
Give the activation script mode 0700. Add a user service override with
`[Service]` and `Environment=SERVESHIFTAI_MANAGED=1 SERVESHIFTAI_PORT=8484`
using your actual server port. Reload the user manager before activating
the new binary. See the
[recovery guide](https://github.com/korranat9/ServeShiftAI/blob/v1.0.0/docs/adr/0012-persistent-installations.md).
