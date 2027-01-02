# HTTP contract

The listener is fixed to IPv4 loopback. The static console, health check, setup status and login are public. External clients use `Authorization: Bearer <token>`. Credentials
are scoped by route. A client token has no administrative authority and an
administrator token is never accepted as an inference token.

## Inference

| Method | Route | Behavior |
| --- | --- | --- |
| GET | `/v1/models` | Lists enabled aliases, including cold services. |
| POST | `/v1/chat/completions` | Resolves the alias, waits for a lease, forwards JSON and streams the response. |
| POST | `/v1/responses` | Stateless JSON or SSE for a `chat_responses` alias. |
| POST | `/v1/embeddings` | JSON input for an `embeddings` alias. |
| POST | `/v1/audio/speech` | Synthesizes audio (`audio/wav`, `audio/mpeg`, `audio/ogg`, `audio/opus`, `audio/aac`, `audio/flac`, `audio/pcm`) for a `speech` alias. |
| POST | `/v1/detections` | Detects objects from an inline base64 image data URI for a `detection` alias. |

Targeted subset of the [OpenAI Chat interface](https://developers.openai.com/api/reference/resources/chat).
Send a string model, nonempty messages array and optional Boolean stream field.
JSON input is limited to 8 MiB. For HTTP and managed children, only the model
field is rewritten. Tool definitions, structured output options, image content
and reasoning fields pass through as JSON. The backend determines support.
Response status and body pass through, including the backend model ID.
The proxy forwards JSON and SSE content types, serves unknown types as binary
and refuses redirects. It never follows client-selected URLs or copies client
authorization headers. There are no synthetic keepalives or gateway retries.
Adjust client timeouts for cold starts. A client SDK may retry independently.

Responses accepts string or array input. The gateway sets `store: false` and rejects
stored, background and previous-ID requests. Send conversation history each time.
Embeddings accepts a string or nonempty array. Each engine determines supported
input types, dimensions and encodings. Speech accepts a nonempty `input` string
(up to 4,096 characters), a `voice` string, optional `response_format`
(`wav`, `mp3`, `opus`, `aac`, `flac` or `pcm`) and optional `speed` (`0.25`–`4.0`).
Detections accepts an inline base64 `image` data URI (`image/png`, `image/jpeg`
or `image/webp`) within the 8 MiB request body limit, optional `threshold`
(`0.0`–`1.0`), `max_detections` (`1`–`500`) and `labels` filter strings. Remote
URLs, file paths, malformed base64 and mismatched PNG, JPEG or WebP signatures
are rejected before admission. Full decoding and pixel limits belong to the
backend. An alias on the wrong
endpoint returns 404 before admission. Multipart file upload is outside this
subset. Disable client-side retries when testing non-idempotent work.

### ComfyUI

Use a dedicated port for each ComfyUI service. The administrator status
includes `workflow_names` for services with operator-provided graphs.
The workflow endpoint returns `builtin_wan` and the `workflow.inputs` and
`workflow.links` constraints alongside the approved prompt.

Prefix the following paths with `/comfy/{service}`. All use inference bearer
auth, including the WebSocket handshake. History, deletion and downloads require
the service to be enabled. They consume no GPU slots. Pass `--workflows <file>`
at daemon startup to bind an operator-reviewed workflow specification (video or
still image) to a ComfyUI service ID; services without an entry use the built-in
Wan 2.2 graph. `--archive-max-jobs` (default 50 terminal renders per account and service)
and `--archive-max-mib` (default 512 MiB total media) bound SQLite retention.

| Method | Route | Behavior |
| --- | --- | --- |
| GET | `/workflow` | Return a valid request containing the approved graph and input summary. |
| POST | `/prompt` | Submit the edited graph and receive a gateway-generated ComfyUI prompt ID. |
| GET | `/queue` | Running IDs in redacted tuples, `gateway_waiting` backlog and `archive` retention usage. |
| GET | `/history` | Return up to 50 recent jobs keyed by prompt ID. |
| GET | `/history/{id}` | Return one job, or an empty object for unknown IDs. |
| DELETE | `/history/{id}` | Delete a completed or failed render (`204`); returns `409` while running. |
| POST | `/interrupt` | Send a scoped interrupt for a running `prompt_id`. Check history for the outcome. |
| GET | `/view?filename={id}.{ext}` | Retrieve the archived output (`mp4`, `png`, `webp` or `jpg`) with its recorded media type. |
| WS | `/ws` | Receive account-scoped `progress` and terminal `executing` events keyed by `data.prompt_id`. |

A running entry may have a `progress` object with `value` and `max`. Terminal
states are `success`, `error`, `narration_error` (or workflow-declared node
codes), `rejected`, `interrupted`, `expired`, `storage_error`, or `missing_output`. Only `success`
sets `status.completed`. When total archived media exceeds `--archive-max-mib`,
the oldest terminal outputs are cleared and marked `expired`. When terminal jobs
for a service exceed `--archive-max-jobs`, the oldest terminal rows are removed.
An output too large to fit by itself becomes `expired` without evicting
other media to make space. Running jobs are never pruned. After connection loss consult history before
submitting again. See the [graph contract](video.md) and [ADR 0006](adr/0006-media-protocols-and-workflow-retention.md).


## API descriptions

The inference token authorizes `GET /openapi.json` for enabled services.
The administrator token authorizes `GET /admin/services/{id}/openapi.json`
for a single AI service, including a disabled definition for review.
[API explorer](explorer.md) documents the schemas and authentication flow.

## Administration

| Method | Route | Result |
| --- | --- | --- |
| GET | `/admin/status` | Current catalog, states, starts, active counts, configured capacity, reservations and waiting tickets. |
| PUT | `/admin/catalog` | Replace the whole registry using its current revision. Returns the new revision. |
| POST | `/admin/services/{id}/drain` | 202 for an idle ready service. Poll until cold. No force-kill option. |

The [demo catalog](../examples/demo.json) is an importable example for revision
zero. Export preserves service definitions and revision. For a deliberate
import, fetch the target revision first and review every replacement.
Credentials, launch profiles and live state are excluded. A stale revision
returns 409. Editing or removing existing reserved or queued services also
returns 409. Changing unrelated cold definitions is allowed.

| Field | Meaning |
| --- | --- |
| id, name | Unique ID up to 48 ASCII letters, digits, underscores or hyphens. Display name up to 96 bytes. |
| enabled, aliases, model | For chat, enabled flag, 1–16 globally unique aliases, upstream model identifier. Aliases are case-sensitive. |
| protocol | Defaults to `chat`. Choose `chat_responses`, `embeddings`, `speech`, `detection` or `comfy` for a live engine. ComfyUI requires empty aliases and model, and concurrency 1. |
| backend, port | mock uses 0, http uses a trusted loopback port, process must match a local profile. HTTP ports must be at least 1024. |
| readiness | Absolute local HTTP path such as /health. No full URLs or traversal. |
| slots, concurrency | Integer reservations up to daemon capacity, 1–128 active requests per service. |
| priority | 0–3, larger values first. Waiting earns one additional rank every two seconds. |
| queue_ms | 10–3600000 ms, including time waiting for readiness. |
| startup_ms, stop_ms | 10–600000 ms each. |
| idle_ms | 0–86400000 ms after the last release. Contention can reclaim idle services sooner. |

## Failure contract

Gateway errors include an error object with code, type and message. Unknown
aliases return 404, saturation 429, queue timeout 504, failed startup 503 and
failed upstream connection 502. Malformed input is a client error. Once the
server has started a stream, a transport error ends it instead of inventing
another response. Check status for `startup_timeout`, `launch_failed`,
`child_exited`, `port_in_use` or `stop_failed`. A failed stop quarantines its
reservation for manual inspection. Never assume it is safe to reuse a real GPU.

## Custom operations

Client requests use `/services/{id}/{path}` and the inference token.
Set `aliases` to an empty array, `model` to an empty string and `operations`
to a nonempty reviewed list. Each record has this shape.

```json
{"method":"GET","path":"/jobs/{id}","status":200,"example":{"status":"ready"}}
```

Only GET, POST, PATCH, PUT and DELETE are registered. Paths are absolute
and at most 512 bytes. Each literal or parameter value is one ASCII segment
of letters, digits, hyphens, underscores, periods or tildes. Traversal,
encoded segments and extra slashes are rejected. A literal beats a template
for mock responses. Duplicate method and template shapes are invalid.
Unregistered operations fail before admission. A mock returns the saved JSON
or an empty 204/205. HTTP and managed controllers remove the service prefix,
preserve the query and body, and forward Accept and Content-Type. Approved security schemes can translate [separate upstream credentials](explorer.md#authentication-beyond-the-gateway). The 8 MiB request limit and streaming rules still apply.

`POST /admin/openapi` accepts raw UTF-8 JSON or YAML up to 512 KiB.
Supported inputs are Swagger 2.0 and OpenAPI 3.0.x or 3.1.x. It returns route
candidates only. The compiler uses the lowest explicit numeric 2xx response,
JSON examples or a bounded subset of schema properties, defaults, enums and
primitive types. Unsupported schema constructs can produce empty objects.
Only local JSON pointers are resolved. Server URLs, base paths and extensions never configure connections. Supported security declarations select credential translation on approved routes. Review paths explicitly.
No request schema validation or asynchronous job tracking is implied.
Maximum 64 operations per service, 16 KiB per example and 256 KiB of combined
input metadata and response examples per preview.

## Controls and capacity

`POST /admin/services/{id}/{action}` accepts `start`, `auto`, `stop`,
`drain` or `probe`. Probe returns JSON with `ready` and `synthetic`. Other
commands return 202 on acceptance. Start can return 409 when placement fails.
See [operator controls](operator.md) for persistence and lifecycle semantics.

`GET /admin/status` includes nullable `host` samples, `free` admission budgets,
`profiles` mapping approved IDs to ports, service `pinned` flags, assigned
`devices` and `blocked_by` for unavailable cold services. GPU samples report
UUID, name, total and free MiB, utilization, temperature, fan and watts where
available. A missing sample or sensor is distinct from a zero reading.

This fragment illustrates the global `budget` and a service's nested
`resources`. Edit them at their respective levels of an exported catalog.
Legacy registries load with simulated defaults and zero resource requests.

```json
{
  "budget": {"live":false,"cpu_threads":12,"ram_mib":49152,"gpus":{"gpu-a":14336,"gpu-b":14336}},
  "resources": {"cpu_threads":4,"ram_mib":8192,"gpu_count":1,"vram_mib":6144,"gpu_ids":["gpu-a"],"exclusive":false}
}
```

## Idle policy

A service may set `idle` to the following object. Omitting it retains the
on-demand lifecycle. Only mock or managed foreground workers are supported.
Use empty model, aliases and operations, port zero and a separate trusted
port-zero launch profile for real workers. An optional absolute `work_dir`
in the profile sets the working directory and HOME for its child.

```json
{"delay_ms":15000,"preemptible":true,"whole_host":false,"restart_ms":0}
```

Delay is 100 to 86,400,000 ms. The retry interval is zero or 1,000 to
86,400,000 ms. Stop pauses persistently and auto resumes scheduling. No
manual start, drain, HTTP probe or inference route is exposed for a worker.
Status reports an optional idle_wait_ms countdown. See [idle policy](idle.md).

Process workers may add `"thermal":{"cutoff_c":80,"cooldown_s":1800}` inside
`idle`. Valid ranges are 40–90 °C and 1–86,400 seconds. Dashboard command
profiles require both this field and `preemptible: true`. Status reports
`idle_cooldowns` as remaining seconds keyed by GPU UUID, and `command_ids`
lists authorized Dashboard profile IDs.

### Owner command profiles

Requires `--allow-idle-commands` and an authenticated owner session.
`GET /admin/idle-commands` returns the current catalog revision and a
`commands` map containing Dashboard profiles only. `PUT /admin/idle-commands`
accepts a single edit and advances the catalog revision on success (202).

```json
{"revision":4,"id":"render","profile":{"executable":"/usr/bin/python3","args":["/opt/jobs/render.py"],"work_dir":"/opt/jobs","port":0}}
```

Use `{"revision":5,"id":"render","remove":true}` to delete an unbound
profile. Conflicts include stale revisions, file profile collisions, active
workers and removal of a bound profile. Saving a new command never starts it.
Read the new revision before adding a service through the catalog endpoint.

## Installation and accounts

See [account setup](adr/0010-account-isolation.md) and [package installation](adr/0009-access-and-installation.md).
The status response includes the authenticated console role. A valid key
without the required administrative role returns 403. Missing, revoked and
wrong-scope credentials return 401.

- Owner-only `GET /admin/accounts` returns users and key metadata.
- Owner-only `POST /admin/accounts` accepts JSON with `action` and `name`.
  Use `create` with a role, `update` with both role and enabled, or `delete`.
  Use `issue` with scope `api` or `console` to receive an ID and one-time
  secret. For `revoke`, supply the full key ID as name.
- Owner and admin `GET /admin/packages` lists services, byte totals and
  registration state without source or target paths. `POST /admin/packages/{id}`
  returns the new revision, 409 for contention or duplicate registration,
  422 for invalid configuration or 502 for a file transfer or verification failure.

### Sessions and service grants

- `POST /auth/login` with action `login`, name, password and optional code
  returns a console session. Passkeys use `passkey-start` and `passkey-finish`
  with a single-use nonce. Challenges expire after two minutes.
- `POST /admin/me` requires a signed-in session bearer. Actions include
  `info`, `issue`, `revoke` with key ID, `logout`, `password`, `register-start`,
  `register-finish`, `totp-start`, `totp-confirm`, `remove-passkey` and `remove-totp`.
- Owner-only `POST /admin/accounts` action `password` takes name and password.
  This resets the user's sign-in methods and invalidates sessions.
- Owners and admins can read `GET /admin/grants`. Send `POST /admin/grants`
  with name, action `limit` and a services array of service IDs, or action
  `all` to include future services. Unavailable services are excluded from
  model listings and published schemas. Direct requests return 404.


### First-run administration

`GET /auth/setup` returns a boolean `required`. On a fresh installation,
`POST /auth/setup` accepts name and password from the configured local
browser origin, creates the protected owner and returns a session. Repeating
setup returns 409. A legacy recovery owner can check `GET /admin/setup`
and provision an account with `POST /admin/setup`. Signed-in clients use
`Authorization: Session <session>` for dashboard inference requests.
See [ADR 0011](adr/0011-first-run.md).

### Private setup invitation

Before a named owner exists, the legacy recovery owner can call
`POST /admin/setup/invite`. The response contains `ticket` and `expires_in`
(900 seconds). Open the dashboard at `/#setup=<ticket>` on the trusted
loopback origin. The dashboard clears the fragment immediately and sends
`Authorization: Setup <ticket>` only to `GET` and `POST /auth/setup`.
The regular local Host and Origin checks apply to submission.

Treat this link as an owner credential. Keep it out of logs, shared browser
profiles and messages. Only the latest invitation works. Restarting the
gateway or creating the first owner invalidates it. Anonymous visitors
continue to see the sign-in screen on an existing installation.

### Usage reporting

Owners and administrators can read `GET /admin/usage` from **Settings →
View usage**. Each row contains `name`, `service`, `today` and `month`
(the last 30 UTC calendar days including today). Rows are ordered by volume.
Requests from personal keys and dashboard sessions count once after acquiring
a service lease. Streaming fragments, history reads, denied requests and
legacy keys do not count. Upstream failures after admission still count.

Daily totals are stored by immutable account ID and service ID. Deleting an
account removes its totals. Reusing a service ID combines its history.
Counters start on upgrade and contain no prompts or outputs. Recording is
best effort during database errors. These figures are unsuitable for billing.

### Operations

See [operations and retention](adr/0013-operations.md) for counting rules.
All routes require console authorization.

| Route | Contract |
| --- | --- |
| `GET /admin/limits` | Owner only. Returns account names, daily and rpm limits, used today and recent counts. |
| `POST /admin/limits` | Owner only. Send `{"name":"alice","daily":1000,"rpm":10}`. Maximum values are 10000000 and 60000. |
| `GET /admin/gpu-history?hours=24` | Owner or admin. Hours must be 1, 24 or 168. Returns server time, step in seconds and points ordered by time and GPU. Each point is [Unix seconds, UUID, name, load %, VRAM %, peak °C, watts]. |
| `GET /admin/alerts` | Owner or admin. Returns rules and events, newest first. |
| `POST /admin/alerts` | Owner or admin. Replace rules with e.g. `{"temperature":80,"vram":95,"errors":true,"denials":true}`. |
| `POST /admin/alerts/ack` | Owner or admin. Send `{"through":12}` to acknowledge incidents through event 12. |

A blocked submission returns HTTP 429 with `error.code` set to
`daily_quota_exceeded` or `rate_limit_exceeded`. A policy storage failure
returns HTTP 503 before scheduling.

The [owner maintenance API](adr/0014-maintenance.md) covers the managed
installation, update and recovery controls. A named owner can also read
the gateway event log on a foreground installation.
