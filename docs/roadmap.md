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
- [ ] Repeat recovery on a dedicated rebootable host and verify additional process supervisors. Physical host reboot and arbitrary descendant recovery remain unverified.

See the [two-card exercise](basalt.md) and [worker ownership limits](adr/0004-idle-workers.md).

## Phase 3 · Protocols and asynchronous work

- [x] Expose a service API explorer with gateway authorization, supported upstream credentials, request examples, streamed previews and OpenAPI 3.0.3 export.
- [x] Import a bounded OpenAPI and Swagger subset, preview examples, publish selected mock routes or forward synchronous HTTP requests to trusted loopback services.
- [x] Verify Embeddings, stateless Responses, ComfyUI tickets, WebSocket progress and Thai video narration on real engines. See the [two-card video exercise](video.md).
- [x] Add standalone speech and detection endpoints and verify them with real backends.
- [x] Retain render IDs and completed MP4s across disconnects and restarts. Mark unfinished jobs interrupted on recovery.
- [x] Evaluate broader workflow compatibility and bounded archive retention. See [ADR 0006](adr/0006-media-protocols-and-workflow-retention.md) and `tests/media_suite.py`.

## Phase 4 · Distribution

Reproducible packages, permission guides, compatibility matrix, dependency and license review, release automation, performance baselines and adapter documentation. Separate gateway overhead from model throughput. Release claims require reproducible evidence.
