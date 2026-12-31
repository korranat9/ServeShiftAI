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
- [ ] Verify CUDA device binding, workload memory growth, release latency and external pressure with isolated foreground engines.
- [ ] Reconcile after failures and machine restart. Add opt-in idle tasks, manual pause, non-preemptible leases and verified handoff. Prove an unrelated task on another card survives.

## Phase 3 · Protocols and asynchronous work

- [x] Import a bounded OpenAPI and Swagger subset, preview examples, publish selected mock routes or forward synchronous HTTP requests to trusted loopback services.
- [ ] Verify native adapters for embeddings, Responses, ComfyUI queues, WebSockets, speech and detection with real backends.
- [ ] Preserve job IDs across disconnects, status checks, crash recovery and output retrieval.

## Phase 4 · Distribution

Reproducible packages, permission guides, compatibility matrix, dependency and license review, release automation, performance baselines and adapter documentation. Separate gateway overhead from model throughput. Release claims require reproducible evidence.
