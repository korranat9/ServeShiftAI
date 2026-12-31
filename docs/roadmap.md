# Roadmap and acceptance

## Phase 1 · Reliable foundation

- [x] Persistent registry with optimistic updates, alias validation and a single local writer.
- [x] Shared slots, configurable priority, bounded waiting, cancellation and failure recovery.
- [x] Cold model discovery, Chat Completions and incremental SSE with one launch per service.
- [x] Operator dashboard with service editing, queue visibility and clear errors.
- [x] Verify cold and warm behavior, draining, timeout paths, tool passthrough and disconnects with deterministic fixtures.

See the [validation guide](validation.md) for reproducible checks and their limits.

## Phase 2 · Physical resources

- [x] Read CPU, RAM and NVIDIA metrics, expose them through the dashboard and CLI and support configurable per-device headroom.
- [x] Verify shared and exclusive reservations, CPU and RAM limits, atomic multi-GPU placement and targeted eviction with mocks.
- [x] Exercise admission on two real NVIDIA devices using synthetic services and measured availability.
- [x] Verify CUDA device binding, workload memory growth, release latency and external pressure with isolated foreground engines.
- [x] Add opt-in idle tasks, manual pause, non-preemptible leases and verified handoff. Prove an unrelated task on another card survives.
- [x] Exercise child exit, failed graceful stop, restart delay, registry reload and abrupt Linux daemon exit. Re-evaluate live telemetry before restarting workers.
- [x] Repeat recovery on a dedicated rebootable host and verify additional process supervisors. Verified `systemd` `KillMode=control-group` detached-descendant cleanup (`tests/supervisor_recovery.py`) and physical Linux host reboot recovery with a live CUDA idle worker under `systemd --user` (`tests/reboot_drill.py`). Non-systemd supervisors remain unverified.

See the [two-card exercise](basalt.md) and [worker ownership limits](adr/0004-idle-workers.md).

## Phase 3 · Protocols and asynchronous work

- [x] Expose a service API explorer with gateway authorization, supported upstream credentials, request examples, streamed previews and OpenAPI 3.0.3 export.
- [x] Import a bounded OpenAPI and Swagger subset, preview examples, publish selected mock routes or forward synchronous HTTP requests to trusted loopback services.
- [x] Verify Embeddings, stateless Responses, ComfyUI tickets, WebSocket progress and Thai video narration on real engines. See the [two-card video exercise](video.md).
- [x] Add standalone speech and detection endpoints and verify them with real backends.
- [x] Retain render IDs and completed MP4s across disconnects and restarts. Mark unfinished jobs interrupted on recovery.
- [x] Evaluate broader workflow compatibility and bounded archive retention. See [ADR 0006](adr/0006-media-protocols-and-workflow-retention.md) and `tests/media_suite.py`.

## Phase 4 · Distribution

- [x] Reproducible single-binary release archives (`scripts/package.sh`), verified byte-for-byte identical across clean target directories on Linux x86_64 and macOS arm64.
- [x] Least-privilege permission guides and `systemd` system/user supervision templates ([permissions.md](permissions.md), `packaging/`, [ADR 0007](adr/0007-distribution-and-supervision.md)).
- [x] Compatibility matrix ([compatibility.md](compatibility.md)) and engine adapter documentation ([adapters.md](adapters.md)).
- [x] Automated dependency and permissive license review (`scripts/audit_deps.py`, [dependencies.md](dependencies.md), [NOTICE](../NOTICE)).
- [x] CI and release automation (`.github/workflows/ci.yml`, `.github/workflows/release.yml`).
- [x] Release performance baselines separating gateway overhead from model inference latency ([benchmarks.md](benchmarks.md), `tests/measure.py`, `tests/benchmark_engines.py`).

## Phase 5 · Local administration

- [x] Install approved models and register services from the dashboard.
- [x] Manage local roles, issue scoped credentials and revoke individual keys.
- [x] Support first-run account setup, private render history and signed-in dashboard inference.
- [ ] Complete a 24-hour simulated gateway soak and review memory samples.
- [x] Exercise E5, RT-DETR and MakHamTTS concurrently with independent restricted sessions. See the [two-minute run](benchmarks.md#concurrent-account-sessions).

## Phase 6 · Persistent operation

- [x] Run an initialized gateway under the user service manager without legacy credentials. See [deployment and recovery](adr/0012-persistent-installations.md).
- [x] Snapshot live SQLite state and configuration, verify integrity and restore into a fresh directory. See `Gateway.test_live_snapshot_and_restore`.

## Phase 7 · Operator-managed models (complete)

Operators choose model weights, quantization and inference engines, then configure the services they want to run. Existing package and CLI tools remain optional.

- [x] Search approved service packages and compare requirements with configured CPU, RAM, slot and eligible GPU budgets.
- [x] Inspect public Hugging Face revisions and license metadata, pin weight checksums and resume downloads from the operator CLI.
- [x] Check common static ComfyUI model references in API graphs and workflow manifests offline.

## Phase 8 · Usage and operations

- [x] Report named-account service admissions today and over 30 UTC days.
- [x] Persist bounded GPU telemetry history beyond the current browser session.
- [x] Enforce configurable quotas and rate limits before starting workloads.
- [x] Deliver opt-in operational alerts.

See [operations and verification](adr/0013-operations.md).

## Version 1.0 · Installation and maintenance

- [x] Install a checked native archive with an interactive wizard.
- [x] Search settings and expose owner maintenance controls.
- [x] Create and restore snapshots from the managed Linux dashboard.
- [x] Search recent gateway events without logging credentials or prompts.
- [x] Check official releases and activate verified Linux binaries.
- [x] Package a setup guide and publish a captioned demonstration.

See [owner maintenance](adr/0014-maintenance.md) and the [installation guide](installation.md).
