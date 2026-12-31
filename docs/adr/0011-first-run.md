# 0011. First-run admin and dashboard inference

Status: accepted. Updates setup and browser authentication in ADR 0010.

## Decision

When the daemon initializes an empty database without an administrator
token, the registry creates a first-run marker before any catalog data.
The marker survives restarting an unfinished installation. Existing databases
never acquire it during upgrades. Supplying a legacy administrator token
seals the public setup path.

Open the dashboard directly at `http://localhost:8484`. Create one admin
account and choose a password of at least 12 characters. The first account
has the protected `owner` role, including user and grant administration.
Creating it, storing the Argon2id hash, starting the session and consuming the
marker happen in one SQLite transaction. A concurrent or repeated claim
cannot create another owner. This account cannot be demoted, disabled or
deleted through the regular user editor. Manage its password, passkey,
authenticator and personal keys under **Settings → Security & API keys**.

The listener is private loopback. Setup checks for matching local Host and
Origin with the configured browser port. For a tunnel with a different
local port set `--passkey-port` to that local port. These checks do not
authenticate local processes. Complete setup immediately on a trusted,
single-user host. On shared hosts preconfigure the recovery token before
starting and restrict access to the listener.

## Existing installations and recovery

An upgraded registry with no named owner requires authorization from the
existing recovery owner. Sign in under **Owner or legacy console access**
and select **Settings → Create admin**, or use a trusted launcher with a
[private setup invitation](../api.md#private-setup-invitation). The invitation
expires after 15 minutes and stays in tab memory only. Reopen the launcher
after a refresh or timeout. Choose an unused username. Existing accounts, grants and render partitions are retained.
A named account starts with its own private archive. Never give users
the shared inference credential to access old renders.

To recover an inaccessible installation, set a new high-entropy
`SERVESHIFTAI_ADMIN_TOKEN` in the private daemon environment and restart.
Use legacy access to reset the account under **Settings → Users & keys**.
Reset removes its sign-in factors and sessions. Review keys separately.
Remove the recovery token and restart when finished unless needed by the CLI.

## Dashboard requests

Password and passkey sessions authorize the explorer, Chat and Studio with
the session's own permissions. The gateway resolves the account, enabled state,
role and current grants on every request. Viewer sessions cannot perform
inference. The dashboard never needs to mint a long-lived key. The explicit
`Session` authorization scheme works only on inference routes with a valid
console session. Server-side forwarding never sends this header upstream.
Imported operations can still need independent upstream credentials.
Generated cURL examples use a placeholder for a personal bearer key.
Legacy console tokens remain administrative credentials and require separate
authorization for inference.

## Checks

Run `scripts/check.sh` and `python3 tests/dashboard.py`. These exercise setup
races, restart, upgrade, role and grant checks, sign-out, mobile layout,
automatic login, and direct requests from the API explorer and Chat.
