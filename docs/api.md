# HTTP contract

The listener is fixed to IPv4 loopback. Except for the static console and
`GET /health`, routes require `Authorization: Bearer <token>`. Credentials
are scoped by route. A client token has no administrative authority and an
administrator token is never accepted as an inference token.

## Inference

| Method | Route | Behavior |
| --- | --- | --- |
| GET | `/v1/models` | Lists enabled aliases, including cold services. |
| POST | `/v1/chat/completions` | Resolves the alias, waits for a lease, forwards JSON and streams the response. |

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

No Responses, file upload, embeddings, ComfyUI or other adapters are currently
implemented. Disable client-side retries when testing non-idempotent work.

## Administration

| Method | Route | Result |
| --- | --- | --- |
| GET | `/admin/status` | Current catalog, states, starts, active counts, simulated capacity, reservations and waiting tickets. |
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
| enabled, aliases, model | Enabled flag, 1–16 globally unique aliases, upstream model identifier. Aliases are case-sensitive. |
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
