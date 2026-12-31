# Roadmap and acceptance

## Phase 1 · Reliable foundation

- [x] Persistent registry with optimistic updates, alias validation and a single local writer.
- [x] Shared slots, configurable priority, bounded waiting, cancellation and failure recovery.
- [x] Cold model discovery, Chat Completions and incremental SSE with one launch per service.
- [x] Operator dashboard with service editing, queue visibility and clear errors.
- [x] Verify cold and warm behavior, draining, timeout paths, tool passthrough and disconnects with deterministic fixtures.

See the [validation guide](validation.md) for reproducible checks and their limits.

## Phase 2 · Physical resources

Add a Linux NVIDIA provider behind a stable identity boundary. Model per-device headroom, exclusive and shared leases, host budgets and external occupation. Prove atomic multi-GPU admission. Reconcile after failures and machine restart. Add opt-in idle tasks, pause and verified handoff. A job on one card must leave unrelated work on another card alone.

## Phase 3 · Protocols and asynchronous work

Extend only where the target backend can honor the contract. Cover embeddings, Responses, native HTTP services, ComfyUI queues, WebSockets, speech and detection. Preserve job IDs across disconnects, status checks, crash recovery and output retrieval.

## Phase 4 · Distribution

Reproducible packages, permission guides, compatibility matrix, dependency and license review, release automation, performance baselines and adapter documentation. Separate gateway overhead from model throughput. Release claims require reproducible evidence.
