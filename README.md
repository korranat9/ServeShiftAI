# ServeShiftAI

**One local endpoint for AI services that do not all fit in memory at once.**

ServeShiftAI is a self-hosted Rust gateway for workstations and home servers. A client asks for a model by name. The gateway finds its service, waits for capacity, starts the service when needed and forwards the request when the backend is ready. Requests sharing a cold service share one startup.

> Phase 1 development preview. Resource slots are simulated. Never use them as a hardware safety guarantee.

## Why this exists

Imagine a chat model, an embedding service and an image generator sharing a workstation. Keeping everything resident may exhaust VRAM. Manually changing client URLs every time a service stops is tedious. ServeShiftAI separates a stable API from the services that come and go behind it. Operators choose which services it can manage. Existing AI engines perform the actual inference.

## Project map

- [Product and scope](docs/product.md) explains the user experience and boundaries.
- [Architecture](docs/architecture.md) describes ownership and lifecycle decisions.
- [Roadmap](docs/roadmap.md) tracks validation criteria and deferred work.
- [Contributing](CONTRIBUTING.md) covers development and review.
- [Security](SECURITY.md) covers local trust and private reports.

## License

[Apache-2.0](LICENSE). Independent implementation. No models, inference engines or third-party executables are bundled.
