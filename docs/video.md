# Share two GPUs across video, embeddings and chat

This optional Linux example combines [Wan 2.2 TI2V 5B](https://docs.comfy.org/tutorials/video/wan/wan2_2),
[MakHamTTS](https://huggingface.co/pythainlp/MakHamTTS),
[RT-DETR r18vd](https://huggingface.co/PekingU/rtdetr_r18vd),
[multilingual E5 Small](https://huggingface.co/intfloat/multilingual-e5-small)
and the [two-card Muse profile](basalt.md). Review the engine and model
licenses before downloading. The repository contains the graphs, an optional
ComfyUI node and standalone speech, detection and embedding servers. No weights
are bundled.

| Service | Device | VRAM reservation | Host RAM | Interface |
| --- | --- | ---: | ---: | --- |
| Wan and CPU narration | First GPU | 13,824 MiB | 24 GiB | ComfyUI (`mp4` or custom `--workflows` `png`) |
| E5 | Second GPU | 2,048 MiB | 4 GiB | Embeddings (`/v1/embeddings`) |
| RT-DETR r18vd | Second GPU | 2,048 MiB | 4 GiB | Detection (`/v1/detections`) |
| MakHamTTS | CPU only | 0 MiB | 1 GiB | Speech (`/v1/audio/speech`) |
| Muse | Both GPUs | 12,288 MiB each | 16 GiB | Chat and stateless Responses |

The example sets exclusive GPU assignments, a 32 GiB host budget and
14,336 MiB per device. Start the daemon with `--slots 3` if you want CPU speech
to run alongside two single-GPU services. Wan can overlap with either E5 or
RT-DETR on the second GPU. Muse waits until both devices are available. Plan
headroom for other applications. Reservations are estimates. Keep services in
**Auto** for switching. **Start** pins a service.

## Prepare an isolated example

Use an unprivileged account, a compatible NVIDIA driver, Python 3.12, uv,
curl, Git and the [Basalt prerequisites](basalt.md). Start from the repository
root. Allow roughly 19 GB for the additional model files plus space for the
Python environment, caches and video output. Use a fresh directory.

```sh
umask 077
media="$PWD/.local/media"
mkdir -p "$media"
git clone --depth 1 --branch v0.50.0 https://github.com/Comfy-Org/ComfyUI.git "$media/comfy"
uv venv --python 3.12 "$media/venv"
export VIRTUAL_ENV="$media/venv"
uv pip install --index https://download.pytorch.org/whl/cu130 torch==2.10.0+cu130 torchvision==0.25.0+cu130
uv pip install -r "$media/comfy/requirements.txt" 'transformers>=4.53,<5' onnxruntime soundfile
uv pip install https://github.com/awslabs/FastThaiG2P/archive/e739b07101fe4bd62ed2efb48361b7680bc3d330.zip
"$media/venv/bin/python" examples/video/download.py "$media"
mkdir "$media/comfy/custom_nodes/serveshift_tts"
cp examples/video/narration.py "$media/comfy/custom_nodes/serveshift_tts/__init__.py"
ln -s "$media/speech" "$media/comfy/models/makham"
cp examples/embeddings.py examples/speech.py examples/detect.py "$media/"
```

The [manifest](../examples/video/models.json) pins model revisions and SHA-256
digests. The downloader verifies existing files and resumes partial transfers.
The tested ComfyUI checkout was `908b255d84823bcd8449ce149bdd1ef3706a6490`.
Only the narration custom node is enabled. The offline flag restricts ComfyUI
features. It does not isolate the process from the network.

Set the three Basalt paths as in the [Muse guide](basalt.md). Use a new
registry, distinct private tokens and unused ports. Review the generated
profiles before launch. Keep the dedicated engines accessible only to trusted
local users. Direct backend access bypasses gateway authentication and leases.

```sh
python3 examples/basalt_pair.py --engine "$BASALT" --python "$ENGINE_PYTHON" \
  --pack "$MUSE_PACK" --media "$media" --out .local/studio
cargo build --locked
bin=target/debug/serveshiftai
"$bin" --profiles .local/studio/profiles.json --db .local/studio/registry.sqlite &
gateway_pid=$!
# Once /health responds, initialize the new registry once.
"$bin" apply .local/studio/catalog.json
```

## Exercise the dashboard

1. Sign in with the administrator token. Choose **Video** beside ComfyUI.
   Authorize with the inference token. Describe the scene and optionally type
   a short sentence in Thai. Select voice, resolution, length, steps and seed.
2. Choose **Generate video**. After submission, **Recent renders** tracks the
   prompt ID. You may close the dialog or browser. Reopen **Video**, authorize
   again and use **Preview** or **Download MP4**. **Interrupt** requests
   cancellation for one running prompt. Wait for its terminal state.
3. During a render open **API** on E5. Select **Try it out** for two normalized
   384-dimensional vectors. The example accepts 1–16 strings, truncates to
   512 tokens and supports float and base64 output. Use query and passage
   prefixes for retrieval.
4. On Muse select **API → POST /v1/responses**. The queue should wait for the
   active render. The gateway archives the clip, drains the idle engines,
   checks fresh telemetry and starts Muse. Set `stream` to true to see SSE.
5. Stop the example gateway with `kill -TERM "$gateway_pid"` when finished.
   Use the same database to revisit completed renders after restart.

## Workflow contract

The [API graph](../examples/video/wan.json) runs at 24 fps. Use
`GET /comfy/wan/workflow` as the request template for
`POST /comfy/wan/prompt`. You may change the following node inputs.

| Node | Editable inputs |
| --- | --- |
| 4 and 5 | Scene and negative text, up to 2,000 and 1,000 characters |
| 6 | Width and height of 416 × 256, 640 × 352 or 768 × 448. Length of 17–121 frames in increments of four |
| 8 | Steps from 4 to 40 and a nonnegative JavaScript-safe integer seed |
| 10 | Narration up to 120 characters, voice female or male, frames equal to node 6 length |

Allow time for the entire sentence. The node centers speech or produces a
silent track when left blank. Overlong speech fails instead of clipping. Audio
is voice-over without lip synchronization. For the full protocol subset and
retention behavior see [API](api.md) and [ADR 0005](adr/0005-render-leases.md).

## Custom workflows and bounded archive retention

Pass `--workflows <file>` at daemon startup to bind an operator-reviewed ComfyUI
workflow JSON specification to a service ID (see
[wan_keyframe.json](../examples/video/wan_keyframe.json) for a single-frame PNG
keyframe workflow using the same Wan 2.2 weights). Only fields explicitly listed
in `inputs` and `links` may vary; every `class_type`, model file and output
`filename_prefix` remains locked to the template. Supported archived output
formats are `mp4`, `png`, `webp` and `jpeg`, verified by filename extension and
magic bytes. Arbitrary client-authored graphs, multi-file batch outputs and
multipart image inputs remain outside this boundary.

Use `--archive-max-jobs` (default 50 terminal renders per account and service) and
`--archive-max-mib` (default 512 MiB total media) to bound SQLite growth. Oldest
completed media blobs expire to `expired` under the byte cap, excess terminal
rows are pruned per account and service, and `DELETE /comfy/{service}/history/{id}` removes
any non-running render immediately.

## Observed on two RTX 5060 Ti 16 GB cards

A Chrome run against the Linux gateway used a 768 × 448 river scene with
97 frames, 26 steps and female Thai narration. The ticket arrived at about
10 seconds. After closing the submitting tab, E5 returned two vectors at 17
seconds. A Muse request then queued. At 192 seconds the gateway had archived
the clip and started draining Wan. Muse began startup at 194 seconds and
returned 323 for 17 times 19 at 213 seconds. These are elapsed times from
one run, including cold starts, scheduling and browser interactions.

The downloaded 4.04-second MP4 had 97 H.264 frames and 24 kHz AAC. Its SHA-256
matched the original after gateway restart while all engines were cold.
The OpenAI Python client received streamed Responses text and decoded E5
base64 embeddings after switching back from Muse. One Thai query ranked
the related English sentence above an unrelated sentence. These samples provide a smoke
test. Language quality needs a larger evaluation. A separate short run
showed live progress and a scoped interrupt at step 2 of 18. The dashboard
reported interruption about two seconds later.

A separate automated run (`tests/media_suite.py`) verified standalone speech,
standalone detection, the custom PNG keyframe workflow, bounded archive
retention and dual-GPU handoff on the same two RTX 5060 Ti 16 GB cards (starting
from 15,689 MiB and 14,884 MiB free VRAM):

- **Standalone MakHamTTS (`/v1/audio/speech`, CPU only)**: cold start plus a
  3.27-second 24 kHz 16-bit mono WAV (157,244 bytes) completed in 4.56 seconds,
  followed by male-voice raw PCM (81,600 bytes).
- **Custom Wan 2.2 PNG workflow (`--workflows examples/video/wan_keyframe.json`,
  GPU 0, `--archive-max-jobs 1 --archive-max-mib 16`)**: first cold 640 × 352
  PNG keyframe (406,794 bytes) completed in 23.63 seconds; second warm keyframe
  (287,873 bytes) completed in 14.54 seconds and automatically evicted the
  first render under the 1-job cap (`stored_media: 1`).
- **Standalone RT-DETR r18vd (`/v1/detections`, GPU 1)**: cold start and
  inference on both Wan-generated 640 × 352 PNG keyframes completed in 6.06
  seconds while ComfyUI remained resident on GPU 0, detecting `bicycle` (0.5858)
  and `chair` (0.4197) in the first scene.
- **Muse handoff and cold archive recovery**: a stateless `POST /v1/responses`
  request drained both single-GPU engines, loaded Muse across both cards and
  returned `323` in 18.9 seconds. After daemon restart while all engines were
  cold, the retained PNG matched byte-for-byte, `DELETE /comfy/keyframe/history/{id}`
  returned 204 and cleared stored archive bytes to zero, and both cards
  returned to their exact baseline free memory (15,689 MiB and 14,884 MiB).

## Check workflow weights offline

Use `python3 scripts/check_workflows.py examples/video/wan.json /path/to/ComfyUI/models`
with an API-format graph or a ServeShiftAI workflow manifest. This reads
static model names without loading custom nodes or starting the engine.
Missing files, dynamic references, unknown loaders and empty inventories
return a nonzero exit status for manual review. The checker restricts
resolved paths to the supplied models directory. It checks presence and
nonzero size only. Verify provenance, hashes and node compatibility separately.
