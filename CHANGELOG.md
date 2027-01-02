# Changelog

## Unreleased

- Manage idle workloads from Settings, including GPU affinity, temperature cutoffs and persistent per-device cooldowns.
- Add opt-in command editing for authenticated owner sessions with `--allow-idle-commands`. Protect registry backups as executable configuration.
- Retire the mining-specific example and service ID rules. Existing local launch profiles remain operator-managed. See [Idle workloads](docs/idle.md) for migration and setup.

## 1.0.0

- Add an installation wizard, searchable settings and a private owner console for snapshots, recovery, update checks and gateway event search.
- Publish native archives for Linux x86-64 and macOS Apple Silicon with a [setup guide](docs/installation.md) and a captioned tour.

### Fixed

- Preserve chat history and structured inputs when editing guided API parameters. Keep measured VRAM separate from reservations and scheduling capacity.
- Validate detection payload signatures before admission and enforce the sample detector's pixel limit before decoding.
- Preserve unrelated archived outputs when a single render exceeds the global byte cap. Report the committed state to subscribers and initialize incremental vacuum for new registries.
- Require a dedicated ComfyUI port per service. Review configurations that share a port before upgrading.

### Added

- Retain seven days of GPU history, enforce per-account quotas and rolling request limits, and show shared alerts with optional browser notifications.

- Run an initialized gateway under the user service manager with daily snapshots, restore checks and versioned release activation.
- Search approved packages, check resource budgets and prepare pinned public model assets from the operator CLI.
- Review daily and rolling 30-day service admissions by account in Settings.

- Let a recovery owner open a private, time-limited setup form for an existing installation.

- First-run setup creates a protected admin without environment tokens. Signed-in accounts can exercise granted services in Chat, Studio and the explorer without entering an API key.

- Private per-account render history, media and events, per-service grants, personal API key management and console sign-in via password or passkey with optional TOTP. New non-admin accounts require explicit service grants.

- Operator-approved one-click packages with verified local or HTTPS assets and examples for E5 and RT-DETR.
- Owner-managed local accounts, role-based console controls, individual API keys and an opt-in simulated soak test.

- Dashboard Studio for operator-reviewed ComfyUI graphs, with bounded input controls and linked dimensions.

- Upgraded dashboard UX with inline SVG telemetry sparklines, CPU/RAM/VRAM radial gauges, per-GPU memory allocation map, one-click service presets, auto-slug IDs, common port/readiness dropdowns, GiB/duration quick-picks, catalog import and guided API explorer forms with detection bounding-box overlays.
- Deterministic single-binary release packaging (`scripts/package.sh`), GitHub Actions CI/release workflows, `systemd` system/user units (`packaging/`), `NOTICE` and automated permissive dependency/license auditing (`scripts/audit_deps.py`).
- Distribution documentation: permissions and supervision guide, compatibility matrix, engine adapter guide, release performance baselines separating gateway overhead from model inference and ADR 0007.
- Linux `systemd` cgroup descendant cleanup verification (`tests/supervisor_recovery.py`), physical host reboot recovery drill (`tests/reboot_drill.py`) and real-engine overhead benchmark (`tests/benchmark_engines.py`).
- Standalone Speech (`/v1/audio/speech`) audio streaming and Detection (`/v1/detections`) inline-image routing with SSRF guards, OpenAPI 3.0.3 export, dashboard previews and real MakHamTTS and RT-DETR examples.
- Operator-reviewed ComfyUI workflow specifications (`--workflows`) supporting MP4, PNG, WebP and JPEG outputs, plus bounded SQLite archive retention (`--archive-max-jobs`, `--archive-max-mib`, automatic expiry/pruning and `DELETE /comfy/{service}/history/{id}`).
- Protocol-aware Embeddings and stateless Responses routing, dashboard tests and OpenAPI examples.
- ComfyUI render leases, authenticated WebSocket progress, durable status and MP4 retrieval.
- Optional Wan 2.2, Thai narration and multilingual E5 examples with pinned model downloads.

- Loopback model discovery and streaming Chat Completions proxy with independent client and administrator credentials.
- Persistent versioned service registry, local launch profiles and an embedded administrative console.
- Shared simulated slots, priority aging, lease-based concurrency, readiness checks and idle shutdown.
- Synthetic test engine, black-box integration tests and an optional SDK smoke check.
- Dashboard and CLI controls for manual startup, probes, automatic mode, draining and persistent disablement.
- System, light and dark themes, host monitoring and per-service CPU, RAM, affinity and VRAM settings.
- Optional live admission from CPU, RAM and NVIDIA measurements with atomic placement across devices.
- Custom HTTP route selection, OpenAPI and Swagger preview, manual route creation and JSON examples.
- Opt-in foreground idle workers, retriable exits, targeted yield, pause and resume, post-exit telemetry checks and a Linux parent-death guard.
- A two-GPU Basalt configuration generator, a CUDA worker and opt-in physical acceptance tests for Muse Glimmer 1.5.
- Per-service API explorer, OpenAPI descriptions, request templates, separate gateway and upstream authentication and a chat test.
