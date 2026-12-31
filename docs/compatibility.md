# Compatibility matrix

Claims below reflect verified test runs only. Untested environments are marked
explicitly.

## Host platforms and toolchains

| Platform | Architecture | Build & Unit Tests | Gateway Contract Tests | Live GPU Telemetry & Placement | Process Supervision |
| --- | --- | --- | --- | --- | --- |
| Ubuntu Linux (kernel 7.0, x86_64) | `x86_64-unknown-linux-gnu` | Verified (`rustc 1.93.1`) | Verified (21/21 incl. Linux pdeathsig) | Verified (2 × RTX 5060 Ti 16 GB, `/usr/bin/nvidia-smi`) | Verified (`setpriv` + `systemd --user` cgroup) |
| macOS (Apple Silicon) | `aarch64-apple-darwin` | Verified (`rustc 1.101.0`) | Verified (19/19; 2 Linux-only skipped) | Simulation & host CPU/RAM only (no NVIDIA telemetry) | Foreground child only (no `setpriv` / `systemd`) |
| Windows | `x86_64-pc-windows-msvc` | Not supported | Not supported | Not supported | Not supported (Unix signals required) |
| Linux ARM64 | `aarch64-unknown-linux-gnu` | Untested | Untested | Untested | Untested |

## Accelerators

| Accelerator | Status | Notes |
| --- | --- | --- |
| NVIDIA CUDA GPUs (Linux) | Verified | Per-device UUID discovery, VRAM/load/temp/power/fan via `/usr/bin/nvidia-smi`, `CUDA_VISIBLE_DEVICES` assignment on managed children. Tested on dual RTX 5060 Ti 16 GB. |
| CPU-only workloads | Verified | `gpu_count: 0` reserves CPU threads and RAM only; sets empty `CUDA_VISIBLE_DEVICES` in live mode. Verified with MakHamTTS ONNX. |
| AMD ROCm / Intel / Apple Metal | Untested | Host CPU/RAM admission and simulation work; GPU telemetry and device pinning are NVIDIA-only in this release. |

## Verified engines and protocols

| Protocol | Route(s) | Verified Backend(s) | Client Verification |
| --- | --- | --- | --- |
| `chat` | `POST /v1/chat/completions`, `GET /v1/models` | Basalt v0.12.0 (Muse Glimmer 1.5 30B NVFP4), synthetic fixture | OpenAI Python SDK 2.54.0, Chrome dashboard, `curl` |
| `chat_responses` | `POST /v1/responses`, `POST /v1/chat/completions` | Basalt v0.12.0 (Muse Glimmer 1.5 30B NVFP4), synthetic fixture | OpenAI Python SDK 2.54.0 (JSON & SSE), Chrome dashboard |
| `embeddings` | `POST /v1/embeddings` | `examples/embeddings.py` (`multilingual-e5-small`), synthetic fixture | OpenAI Python SDK 2.54.0 (`float` & `base64`), Chrome dashboard |
| `speech` | `POST /v1/audio/speech` | `examples/speech.py` (`MakHamTTS` ONNX), synthetic fixture | OpenAI Python SDK 2.54.0 (`wav`), direct HTTP (`wav` & `pcm`), Chrome explorer |
| `detection` | `POST /v1/detections` | `examples/detect.py` (`PekingU/rtdetr_r18vd` CUDA), synthetic fixture | Direct HTTP on real Wan PNG keyframes, Chrome explorer |
| `comfy` | `/comfy/{service}/*` | ComfyUI v0.50.0 (Wan 2.2 TI2V 5B MP4 + Thai narration, Wan 2.2 PNG keyframe via `--workflows`), synthetic fixture | Chrome dashboard, WebSocket progress, restart archival & `DELETE` |
| `custom` | `/services/{id}/*` | Loopback HTTP / managed child + mock OpenAPI 3.0/3.1 & Swagger 2.0 | Chrome explorer, upstream Bearer/Basic/Header auth translation |
| `idle` | None (background only) | `examples/idle_cuda.cu`, synthetic child | Live preemption, non-preemptible protection, recovery tests |

## Explicit non-goals in this release

- Multi-host clustering or remote worker orchestration
- Hardware memory enforcement (`cgroups` memory limits or MIG partitioning)
- Unbounded/arbitrary client-submitted ComfyUI graphs or multipart file uploads
- Speech-to-text transcription (`/v1/audio/transcriptions`) and reranking endpoints
- Public internet exposure without a private tunnel or authenticated reverse proxy
