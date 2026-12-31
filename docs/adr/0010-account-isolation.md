# 0010. Account sign-in and private render archives

Status: accepted. Supersedes the access model in ADR 0009.

## Setup

[ADR 0011](0011-first-run.md) updates first-run setup and browser inference.

1. Open the dashboard at `http://localhost:8484`. Create the initial admin account. Existing installations can use the recovery credential to provision it.
2. Open **Settings → Users & keys**. Create a username, select its role and choose **Set password**. Use a unique password of at least 12 characters. Share initial credentials privately and change the password on first use.
3. In **Settings → Service access**, grant individual services or explicitly allow every current and future service. Both owner and admin can manage grants. Only the owner creates and resets other accounts.
4. Lock the console. Sign in with the username and password. **Settings → Security & API keys** manages personal API keys, password changes, passkeys and authenticator codes. Copy new API keys immediately. Use an API key for external clients. The explorer uses the signed-in session. It cannot sign in to the dashboard.
5. To add a passkey, enter the current password and confirm the browser prompt. One credential is supported per account. Remove it before replacement. For 2FA, enter the password, scan the QR code locally and confirm a six-digit authenticator code. Security changes sign out all sessions. Wait for a fresh code after enrollment.

The passkey relying party is `localhost`. ServeShiftAI verifies the exact HTTP
origin and requires user verification and a discoverable credential. Use the
same trusted localhost port for enrollment and sign-in. For an SSH forward,
set `--passkey-port` to the browser-facing port if different from the daemon
port. Use a browser with WebAuthn JSON support. IP literals, arbitrary proxy
origins and public deployments are outside this configuration.

## Identity and sessions

The daemon stores Argon2id password hashes, WebAuthn public credentials and
TOTP seeds in the private registry. Protect the database and backups like
credentials. The TOTP seed must be readable by the verifier. Keep clocks
synchronized. Enabling TOTP requires a fresh code on both password and
passkey sign-in. API clients continue using bearer keys. A password or factor
reset does not rotate those keys. Revoke them separately if compromised.

The browser keeps a separate eight-hour opaque session in memory. Sign out
to revoke it. Reloading clears browser state. Session and API key digests
are stored in SQLite. Console keys from earlier versions stop working once
a password is set. The environment owner token remains an independent
recovery credential. Rate limiting is process-wide. The gateway is intended
for a private host with trusted operators.

## Authorization and data

New non-admin users have no service access until explicitly granted.
Accounts migrated from the earlier registry retain their existing access
until restricted. Admins always have full service access. Viewers monitor,
clients run inference and operators can also control services. Grants use
stable service IDs. Review policies before reusing an ID. Restriction
changes affect subsequent requests and the next WebSocket event. An
already admitted job can finish.

Each account receives a random internal ID. The render store uses an
internal account and service partition, separate from the public service
ID. The delimiter cannot occur in a registered service ID. History, media,
interrupts, deletion, event delivery and archive counters use this partition.
API key rotation preserves access. Recreating a username cannot inherit
files. Legacy environment-token renders stay in their original partition.
Never distribute the shared environment tokens as personal credentials.

The row limit applies per account and service. The archive byte budget is
global and can expire older media across partitions. Account deletion makes
its previous partition inaccessible but does not erase engine files.
Hardware telemetry and scheduling capacity remain shared. The boundary
covers gateway-managed records and media. It does not sandbox an upstream
engine, its direct ports, logs, filesystem or custom API storage. Keep those
private to the operator. Do not expose an upstream history route as a shared
custom operation.

## Verification

Run `scripts/check.sh` and `python3 tests/dashboard.py` with Chrome and
playwright-core available. The browser test uses a temporary virtual
authenticator. The gateway suite checks password sessions, TOTP enrollment
and replay, service grants, key rotation, account recreation and denied
cross-account access to render files.
