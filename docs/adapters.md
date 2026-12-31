# Writing engine adapters for ServeShiftAI

ServeShiftAI does not bundle inference engines. Any local server that listens on
`127.0.0.1` and follows the lifecycle and HTTP contracts below can run behind
the gateway as an **External HTTP** service or a **Managed child** profile.

## Lifecycle requirements for managed children

A managed profile (`--profiles profiles.json`) must satisfy six rules:

1. **Stay in the foreground**: Do not daemonize or double-fork. The gateway
   monitors the direct child PID and sends `SIGTERM` on idle release or yield.
2. **Keep standard input open**: The daemon passes a cloned registry lock file
   descriptor on `stdin` so a replacement daemon cannot race a surviving child.
3. **Bind strictly to `127.0.0.1:<port>`**: Match the port declared in the
   profile. Never listen on `0.0.0.0` unless isolated by another boundary.
4. **Report readiness honestly**: Return HTTP `2xx` on the configured readiness
   path (for example `/health` or `/api/system_stats`) *only after* weights are
   loaded and the engine can accept inference immediately. Returning `503` while
   loading (like Basalt's `--health-loading 503`) prevents premature traffic.
5. **Honor `CUDA_VISIBLE_DEVICES`**: In live mode, ServeShiftAI sets
   `CUDA_VISIBLE_DEVICES` to the assigned comma-separated NVIDIA UUIDs (or `""`
   for `gpu_count: 0`). Load CUDA contexts only on visible devices.
6. **Exit cleanly on `SIGTERM`**: Release GPU memory and exit within `stop_ms`.
   Keep `HF_HUB_OFFLINE=1` / offline flags enabled when weights are local so
   startup never blocks on external networks.

Managed children start with a clean environment (`env_clear()`, minimal `PATH`,
optional `HOME`/`work_dir`, and `CUDA_VISIBLE_DEVICES` in live mode). Gateway
tokens are never inherited by children and never forwarded in `Authorization`.

## Protocol contracts

### `chat` and `chat_responses`

- Serve `POST /v1/chat/completions` (and `POST /v1/responses` for
  `chat_responses`).
- Expect JSON with `"model"` rewritten to the service's configured upstream
  `model` string.
- For streaming responses (`"stream": true`), return `Content-Type: text/event-stream`
  and flush each `data: ...` event immediately; the gateway holds the lease
  until the stream ends or the client disconnects.
- For `chat_responses`, respect `"store": false` (stateless mode).

### `embeddings`

- Serve `POST /v1/embeddings` returning `Content-Type: application/json`.
- See [examples/embeddings.py](../examples/embeddings.py) (64 lines, `aiohttp` +
  `transformers` with `local_files_only=True, use_safetensors=True`).

### `speech`

- Serve `POST /v1/audio/speech` accepting JSON `model`, `input`, `voice`,
  optional `response_format` (`wav`, `mp3`, `opus`, `aac`, `flac`, `pcm`) and
  optional `speed` (`0.25`–`4.0`).
- Return raw audio bytes with an allowed MIME type (`audio/wav`, `audio/mpeg`,
  `audio/ogg`, `audio/opus`, `audio/aac`, `audio/flac` or `audio/pcm`).
- See [examples/speech.py](../examples/speech.py) for a CPU-only MakHamTTS ONNX
  adapter compatible with the OpenAI Python SDK.

### `detection`

- Serve `POST /v1/detections` accepting JSON `model`, inline base64 `image`
  (`data:image/{png,jpeg,webp};base64,...`), optional `threshold`,
  `max_detections` and `labels`.
- Never fetch external URLs or read local paths from the `image` field. Enforce
  an image pixel cap (such as Pillow's `Image.MAX_IMAGE_PIXELS`) before decoding.
- Return `Content-Type: application/json` with `{object, model, image: {width, height}, data: [{label, confidence, box: {x1, y1, x2, y2}}]}`.
- See [examples/detect.py](../examples/detect.py) for an RT-DETR CUDA adapter.

### `comfy` (operator-reviewed workflows)

- Run a dedicated single-job ComfyUI instance (`concurrency: 1`, readiness
  `/api/system_stats`, `--offline --disable-auto-launch`).
- To support a workflow other than the built-in Wan 2.2 MP4 graph, supply a
  trusted local `--workflows workflows.json` file mapping `<service_id>` to a
  workflow specification:
  - `graph`: exact ComfyUI API prompt JSON
  - `output`: `{node, subfolder, format ("mp4"|"png"|"webp"|"jpeg"), max_mib}`
  - `inputs`: allowlist of `{node, field, kind ("string"|"integer"|"number"|"boolean"), ...}`
  - `links`: optional `equal` or `map` invariants between fields
  - `error_nodes`: optional map from custom `node_type` to gateway status code
- See [examples/video/wan_keyframe.json](../examples/video/wan_keyframe.json)
  for a complete single-frame PNG workflow specification.

### `custom` (OpenAPI / Swagger) and `idle` workers

- For arbitrary synchronous JSON APIs, import an OpenAPI 3.0/3.1 or Swagger 2.0
  file (or add routes manually) and expose reviewed operations under
  `/services/{id}/{path}` ([explorer.md](explorer.md)).
- For opt-in idle GPU background workers, use a port-zero profile that respects
  `CUDA_VISIBLE_DEVICES`, handles `SIGTERM` promptly and holds `stdin` open
  ([idle.md](idle.md), [examples/idle_cuda.cu](../examples/idle_cuda.cu)).
