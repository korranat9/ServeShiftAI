# 0015 · Recognize a supervised Docker mining worker

Superseded by [ADR 0016](0016-dashboard-workers.md). This record describes the earlier implementation.

Use the existing idle admission path, including exclusive reservations, preemption,
fresh telemetry after exit and persistent pause. No new control route, schema
migration, pool credentials or browser-provided command is required. Reserve the
prefix `pearl-gpu-` for installed process profiles with one eligible GPU and
mandatory interruption. Check existing IDs before upgrading.

The foreground supervisor owns an attached container. Docker writes a full
container ID in a private directory under the supervisor's PID. For pressure
accounting only, discount a CUDA process whose unified cgroup exactly matches
that ID. Fail closed to normal external pressure accounting on missing metadata
or unsupported layouts. Never signal a PID inferred from telemetry. The CID file
is trusted operator state. Keep the directory private and outside the container.

The container gets one UUID, read-only root, temporary working space, no added
capabilities and outbound network access. The launcher requires trusted Docker
access, which can confer host administrator privileges. Never expose the socket
inside the container. A networked third-party binary still carries supply chain,
power and payout risks. Installation and activation remain separate decisions.

Validate scope matching with the runtime unit test, existing idle admission tests
and a live two-device handoff. A worker being ready indicates a live supervisor.
Only a pool event establishes a connection. A connection does not prove payout.
