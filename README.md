# ServeShiftAI

**One local endpoint for AI services that do not all fit in memory at once.**

ServeShiftAI is a self-hosted Rust gateway for workstations and home servers. A client asks for a model by name. The gateway finds its service, waits for capacity, starts the service when needed and forwards the request when the backend is ready. Requests sharing a cold service share one startup.

> Phase 1 development preview. Resource slots are simulated. Never use them as a hardware safety guarantee.

## Why this exists

Imagine a chat model, an embedding service and an image generator sharing a workstation. Keeping everything resident may exhaust VRAM. Manually changing client URLs every time a service stops is tedious. ServeShiftAI separates a stable API from the services that come and go behind it. Operators choose which services it can manage. Existing AI engines perform the actual inference.

![ServeShiftAI console with a cold demo service and an empty request queue](docs/images/dashboard.png)

## Try it locally

Use a recent stable Rust toolchain and a C compiler on Linux or macOS.
Run in a private shell. The mock demo has no external dependencies at runtime.

```sh
git clone https://github.com/korranat9/ServeShiftAI.git
cd ServeShiftAI
umask 077
export SERVESHIFTAI_ADMIN_TOKEN="$(openssl rand -hex 32)"
export SERVESHIFTAI_API_TOKEN="$(openssl rand -hex 32)"
cargo run --locked -- --demo
```

Open [the dashboard](http://127.0.0.1:8484) and enter the administrator token.
Use the inference token for API calls. The [walkthrough](docs/quickstart.md)
shows how to stream a response, register an existing service or launch a
controlled test child. Start without `--demo` for an empty new registry.

| Available in this preview | Boundary |
| --- | --- |
| Model discovery and Chat Completions | OpenAI-compatible subset including SSE. No hosted API key required. |
| Admin console | Add, edit, disable, drain and remove services. Inspect waiting requests and export a catalog. |
| Shared scheduling | Simulated resource slots, priority aging, bounded queues and idle release. |
| Lifecycle | Mock, external loopback HTTP or a trusted foreground child. No automatic hardware assignment. |

## Project map

- [HTTP contract](docs/api.md) lists endpoints, permissions, fields and errors.
- [Validation guide](docs/validation.md) describes tests, fixtures and evidence limits.

- [Product and scope](docs/product.md) explains the user experience and boundaries.
- [Architecture](docs/architecture.md) describes ownership and lifecycle decisions.
- [Roadmap](docs/roadmap.md) tracks validation criteria and deferred work.
- [Contributing](CONTRIBUTING.md) covers development and review.
- [Security](SECURITY.md) covers local trust and private reports.

## License

[Apache-2.0](LICENSE). Independent implementation. No models, inference engines or third-party executables are bundled.
