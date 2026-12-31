# Test a service from the dashboard

The API button opens a local request editor. It uses the origin you opened,
including a forwarded SSH port. All calls target that gateway. An idle worker
has no inference route. **Test** checks readiness without launching the engine.
**API → Try it out** submits actual work, which may start a service.

1. Sign in with your account.
2. Choose **API** beside a service and select an operation. Read its method and full URL. **Copy URL** copies the current parameter values.
3. Account sessions are authorized automatically according to current service grants. For legacy console access only, enter a personal API key under **Gateway · HTTP Bearer** and press **Authorize**. The gateway verifies it with `GET /v1/models`. The admin token cannot authorize inference.
4. For an authenticated upstream, choose the declared scheme and enter separate credentials. Only the upstream can validate those credentials.
5. Review path and query fields, edit the JSON body (or pick a local image file on `POST /v1/detections`, encoded in the browser as a base64 data URI) and select **Try it out**. Live requests can change upstream state. You can cancel an in-flight request. Inspect the HTTP status, media type, elapsed time and response. An SSE response appears as events arrive, audio responses render an inline player with a download link, and archived ComfyUI videos or images open in **Recent renders**. The console truncates large text previews and cancels the reader at 256,000 characters.
6. Expand **cURL example** to copy the call. It uses environment variables for credentials. The body, query values and URL are included. Keep private data out of examples and transcripts.
7. Close the request editor to discard upstream credentials. **Sign out** ends your dashboard session.

**OpenAPI JSON** downloads an OpenAPI 3.0.3 description for the selected service.
The document contains the current origin and gateway paths. For all enabled
services use the inference token on `GET /openapi.json`. Model discovery lists
enabled model aliases across the gateway. Select **Chat** for a simpler single
prompt. Use **API** for custom parameters, JSON or streaming.

| Default demo URL | Method | Purpose |
| --- | --- | --- |
| `http://127.0.0.1:8484/v1/models` | GET | Verify access and discover model IDs. |
| `http://127.0.0.1:8484/v1/chat/completions` | POST | Send messages to a model alias. |
| `http://127.0.0.1:8484/services/vision/detect` | POST | Call the optional imported detection example. |
| `http://127.0.0.1:8484/services/vision/jobs/42` | GET | Fill a path parameter on an imported example. |

```sh
curl -N http://127.0.0.1:8484/v1/chat/completions \
  -H "Authorization: Bearer $SERVESHIFTAI_API_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"model":"demo-chat","messages":[{"role":"user","content":"Hello"}],"stream":true}'
```

![API explorer showing a synthetic chat operation](images/explorer.png)

## Authentication beyond the gateway

The gateway always expects `Authorization: Bearer <inference token>`.
Its bearer header is consumed locally. The importer reads global and
operation-specific security requirements from OpenAPI 3 or Swagger 2. An
operation can override global settings. Credentials supplied in the explorer
are kept in memory for the current dialog. On approved custom HTTP operations
the gateway translates the following explicit client headers.

| Upstream scheme | Header sent to gateway | Header sent to engine |
| --- | --- | --- |
| HTTP Bearer | `X-ServeShift-Authorization: Bearer <token>` | `Authorization: Bearer <token>` |
| HTTP Basic | `X-ServeShift-Authorization: Basic <base64>` | `Authorization: Basic <base64>` |
| API key header | `X-ServeShift-Key: <key>` | The approved header name from the spec |

Supported API key names include API-Key, ApiKey and X-prefixed names ending
in Key or Token. Forwarded and ServeShift control headers are excluded.
These names are validated again when saving the catalog. Mock responses need
only the gateway token. Use a trusted loopback backend and an encrypted tunnel
when accessing the dashboard remotely. Basic authentication uses reversible
encoding. It provides no encryption by itself.

OAuth flows, signed requests, cookie credentials, query keys, simultaneous
multi-scheme requirements and automatic token refresh are outside this preview.
Unsupported requirements block forwarding unless the operation also offers a
supported alternative. Query fields are simple scalar values. The exporter
describes published routes and examples, without replaying arbitrary upstream
URLs, callbacks or untrusted schema extensions. Re-import an older specification
to pick up input metadata. Review each granted method before saving.


## Guided requests

For chat, edit the last user message in the form. Use JSON for structured
content and Responses input arrays. Changing the stream flag or token limit
preserves the rest of the payload. Invalid JSON needs correction before the
form can update it.

Choose **Studio** for an operator-approved ComfyUI graph or **Video** for
the built-in Wan workflow. Authorize to load the approved graph. Studio
renders editable fields from the workflow specification. A unique linked
value such as keyframe height follows its controlling field automatically.
The JSON preview is read-only. Use **Recent renders** to retrieve an image
or clip after the engine unloads.

The speech example reads digits by default. Enter a sentence in the language
supported by your engine. For the optional physical smoke test or benchmark,
set `SERVESHIFTAI_SPEECH_SAMPLE` to a short local phrase before running it.
