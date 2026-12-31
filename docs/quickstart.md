# Local walkthrough

## Requirements

Use a recent stable Rust toolchain with Cargo, a C compiler for bundled SQLite and an unprivileged Unix account. Linux is the first deployment target. macOS works for the mock and loopback development path. The daemon uses Unix process signals. On Linux, managed children require /usr/bin/setpriv from util-linux. No Python, frontend build pipeline, GPU or inference engine is required at runtime.

## Start with the synthetic service

Run the following from the repository root in a private terminal. Use separate random values. The demo registry is created once.

```sh
umask 077
mkdir -p .local
cargo build --locked
target/debug/serveshiftai --demo --db .local/demo.sqlite &
gateway_pid=$!
```

Open [the console](http://localhost:8484/) on your private workstation and
create your admin account. Select **Services → Demo assistant → API** and
press **Try it out**, or use **Chat**. The dashboard uses your current session.
Enable a passkey and 2FA in **Settings → Security & API keys**. See the
[upgrade guide](adr/0011-first-run.md) for an existing installation.

For external requests, issue a personal API key under **Settings → Security
& API keys**. In Bash, read it without recording it in shell history.

```bash
read -rsp 'Personal API key ' SERVESHIFTAI_API_TOKEN
echo
curl -fsS http://127.0.0.1:8484/v1/models \
  -H "Authorization: Bearer $SERVESHIFTAI_API_TOKEN"

curl -fsSN http://127.0.0.1:8484/v1/chat/completions \
  -H "Authorization: Bearer $SERVESHIFTAI_API_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"model":"demo-chat","messages":[{"role":"user","content":"Hello"}],"stream":true}'
```

Look for a synthetic assistant response followed by `data: [DONE]`. Try
`demo-fast` within 15 seconds. It shares the same service and reuses the warm
reservation. The dashboard should return to zero reserved slots after the idle
period. Very short states may fall between one-second refreshes.

Stop the exact process started in this shell with `kill -TERM "$gateway_pid"`
and `wait "$gateway_pid"`. Restart with the same database to keep the registry.
The `--demo` flag never overwrites an edited registry. For an empty installation,
omit it and choose a new database path.

## Register an existing engine

Select **Add service**. Enter a display name, a unique service ID, the client
aliases and the exact model ID accepted by your backend. Select **External HTTP**
and the port of a trusted local server. The upstream must serve a 2xx readiness
endpoint and `POST /v1/chat/completions` on 127.0.0.1. The gateway does not
send the client's bearer token to the backend. Use this mode for a server
you manage yourself. Releasing its slots cannot unload its model.

## Let the gateway start a test child

The example below grants the daemon permission to run one specific Python
fixture with a fixed port. Use a fresh database. Stop the previous demo first.
The fixture deliberately echoes synthetic test inputs for verification. Never
use it with sensitive prompts.

```sh
python3 - <<'PY'
import json, pathlib, sys
path = pathlib.Path("examples/fixture.py").resolve()
profile = {"fixture": {"executable": sys.executable, "args": [str(path), "18922"], "port": 18922}}
pathlib.Path(".local/profiles.json").write_text(json.dumps(profile))
PY
target/debug/serveshiftai --db .local/child.sqlite --profiles .local/profiles.json
```

In the console, add **Managed child** with ID `fixture`, alias `demo-chat`,
upstream model `synthetic`, port `18922`, readiness `/health` and an idle
timeout of 5000 ms. Use the chat example from another terminal with the client
token. Observe readiness, response streaming and shutdown. The profile
is administrator-controlled, never part of a dashboard export.

For other engines choose an absolute executable path and a JSON array of
literal arguments. Launch only foreground programs serving on the configured
loopback port. The child gets a minimal PATH and no inherited secrets.
Shell interpolation, daemonizing backends, descendants that outlive the direct
child and third-party credentials are outside this preview's contract.

See the [operator guide](operator.md) for CLI commands, importing APIs, live telemetry and GPU selection.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| 401 | Sign in again or check that the external client has a valid personal key. |
| 409 | Reload stale settings. Wait for requests to finish, drain an idle service and retry once it is cold. |
| 422 | Check aliases, unique IDs, port conflicts, slot count and launch profile. |
| Startup failure | Inspect the service error on the dashboard. Check the executable, listener, readiness path and deadline. Child output is discarded. |
| Registry already in use | One daemon per database. Stop the original owner cleanly. |
| Port already in use | Do not kill the listener. Investigate ownership or select another port. |
