# Contributing to ServeShiftAI

Read the [product brief](docs/product.md), [architecture](docs/architecture.md) and [roadmap](docs/roadmap.md) before selecting an issue. Open a discussion before changing public interfaces. Use English for code, documentation, issues and commits.

1. Fork the repository and create a short-lived branch from main.
2. Install current stable Rust with rustfmt and Clippy. Use a private local directory for temporary state.
3. Keep one behavior change per pull request. Add tests covering success and failure. Update examples, API docs and decisions when contracts change.
4. Run `scripts/check.sh` and review [AGENTS.md](AGENTS.md). Report skipped checks and platform limits.
5. Include a reproduction, observable outcome and rollback considerations. Use synthetic requests and redact machine-specific output.

Contributions are licensed under Apache-2.0. Do not submit third-party code without compatible licensing and provenance. Treat other contributors respectfully and keep reviews focused on the work.
