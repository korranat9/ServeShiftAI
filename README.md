# ServeShiftAI

[Install v1.0](docs/installation.md) · [Downloads](https://github.com/korranat9/ServeShiftAI/releases/tag/v1.0.0) · [Watch the 35-second tour](https://github.com/korranat9/ServeShiftAI/releases/download/v1.0.0/ServeShiftAI-1.0-tour.mp4)

**One local endpoint for AI services that do not all fit in memory at once.**

ServeShiftAI is a self-hosted Rust gateway for workstations and home servers. A client asks for a model by name. The gateway finds its service, waits for capacity, starts the service when needed and forwards the request when the backend is ready. Requests sharing a cold service share one startup.

> v1.0.0. Simulation is the default. Opt-in live admission uses CPU, RAM and per-GPU measurements. Reservations cannot enforce hardware isolation.

Use **Services → Install** for [approved model packages](docs/adr/0009-access-and-installation.md). Set up [personal accounts, service permissions, passkeys and 2FA](docs/adr/0010-account-isolation.md) under **Settings**.

Review [GPU history, per-account limits and alerts](docs/adr/0013-operations.md) in Overview and Settings.

## Why this exists

Imagine a chat model, an embedding service and an image generator sharing a workstation. Keeping everything resident may exhaust VRAM. Manually changing client URLs every time a service stops is tedious. ServeShiftAI separates a stable API from the services that come and go behind it. Operators choose which services it can manage. Existing AI engines perform the actual inference.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dashboard-dark.png">
  <img alt="ServeShiftAI console showing a chat service and a detector sharing a simulated budget" src="docs/images/dashboard.png">
</picture>

*Demo registry with synthetic telemetry. [Light view](docs/images/dashboard.png) · [Dark view](docs/images/dashboard-dark.png)*

## Try it locally

Use a recent stable Rust toolchain and a C compiler on Linux or macOS.
Run in a private shell. The mock demo has no external dependencies at runtime.

```sh
git clone https://github.com/korranat9/ServeShiftAI.git
cd ServeShiftAI
umask 077
cargo run --locked -- --demo
```

Open [the dashboard](http://localhost:8484) and create your admin account.
Choose **Services → API** to test a model in your signed-in session.
For existing registries, see [upgrade and recovery](docs/adr/0011-first-run.md).
The [walkthrough](docs/quickstart.md)
shows how to stream a response, register an existing service or launch a
controlled test child. Start without `--demo` for an empty new registry.

| Available in this preview | Boundary |
| --- | --- |
| Model discovery and Chat Completions | OpenAI-compatible subset including SSE. No hosted API key required. |
| Responses and Embeddings | Stateless JSON or SSE responses, and model-specific embedding formats. |
| Speech and Detection | Standalone `/v1/audio/speech` audio streaming and `/v1/detections` inline-image detection. |
| ComfyUI workflows | Operator-reviewed video or image graphs (built-in Wan 2.2 + Thai narration or `--workflows`), WebSocket progress and bounded SQLite retention. |
| Dashboard and CLI | Start, stop, probe, drain, return to auto, edit the registry and watch host resources. |
| Custom APIs | Import OpenAPI or Swagger, select paths or add a route manually. Mock JSON or forward to a trusted local backend. |
| Shared scheduling | CPU, RAM and atomic per-device VRAM budgets, priority aging, bounded queues and idle release. |
| Lifecycle | Mock, external loopback HTTP or a trusted foreground child. Live mode passes assigned device UUIDs to managed CUDA children. |

## Use two GPUs

The [Basalt and Muse Glimmer walkthrough](docs/basalt.md) covers a real 30B model split across two 16 GB NVIDIA cards, optional CUDA background work and measured handoff times. Idle work is off by default. A worker can yield only when its operator allows interruption. The scheduler waits for process exit and a new memory sample before admitting a replacement.

Open **API** beside an AI service to see its full URL, run an example request or copy cURL. The [API explorer guide](docs/explorer.md) explains separate upstream credentials and downloadable OpenAPI descriptions.

The [multimedia walkthrough](docs/video.md) adds Wan 2.2, standalone MakHamTTS speech, RT-DETR object detection, multilingual E5, custom ComfyUI image workflows and bounded archive retention. Choose **Video** for the guided editor or **API** to test speech, detection, embeddings and chat. You can close the tab, let a render finish and return to **Recent renders** after the chat model has reclaimed both GPUs.

## Run a program on spare GPUs

Choose **Settings → Idle workloads** to manage background work. The gateway
accepts operator-provided profiles by default. With `--allow-idle-commands`,
a signed-in owner can define a foreground executable and arguments from
**Commands**. This grants host code execution as the gateway account. Read
[the setup guide](docs/idle.md) before enabling it. New workers start paused.

## Project map

- [Idle workloads](docs/idle.md) covers owner-defined commands, GPU selection, temperature cutoffs and cooldowns.
- [Hardware example](docs/basalt.md) includes setup, test commands and measurement limits.
- [Operator guide](docs/operator.md) covers Dashboard controls, CLI examples and resource planning.
- [HTTP contract](docs/api.md) lists endpoints, permissions, fields and errors.
- [Permissions and supervision](docs/permissions.md) covers least-privilege Linux setup and `systemd` cgroups.
- [Engine adapters](docs/adapters.md) explains how to connect local AI servers to ServeShiftAI.
- [Compatibility matrix](docs/compatibility.md) lists verified platforms, engines and boundaries.
- [Performance baselines](docs/benchmarks.md) separates gateway overhead from engine inference latency.
- [Dependencies and licenses](docs/dependencies.md) summarizes the audited `Cargo.lock` inventory.
- [Validation guide](docs/validation.md) describes tests, fixtures and evidence limits.
- [Product and scope](docs/product.md) explains the user experience and boundaries.
- [Architecture](docs/architecture.md) describes ownership and lifecycle decisions.
- [Roadmap](docs/roadmap.md) tracks validation criteria and deferred work.
- [Contributing](CONTRIBUTING.md) covers development and review.
- [Security](SECURITY.md) covers local trust and private reports.

## License

[Apache-2.0](LICENSE). Independent implementation. No models, inference engines or third-party executables are bundled.
