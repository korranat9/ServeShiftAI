# Architecture

One daemon hosts an HTTP boundary and a single scheduling authority. Integrations do not need a cluster, a GPU driver or a separate control-plane deployment.

```mermaid
flowchart LR
    App --> API[Models, chat and custom routes]
    Web[Local dashboard] --> Admin[Admin API]
    Web --> API
    CLI --> Admin
    Planner --> Registry[(SQLite)]
    Sampler[Host and GPU measurements] --> Planner
    Admin --> Planner[Admission and leases]
    API --> Planner
    Idle[Idle policy] --> Planner
    Planner --> Lifecycle[Mock, HTTP or child controller]
    Lifecycle --> Backend[Local engine]
    API -->|request with lease| Backend
```

| Boundary | Owns | Must never own |
| --- | --- | --- |
| registry | Validated service definitions, aliases, revision and persistence | Launching workloads |
| runtime | Priority, waiting, reservations, readiness and release | HTTP payloads or credentials |
| daemon | Routing, auth, streaming, operator surface | Independent resource decisions per client |
| web | Service editing, owner command forms and status | Launch authorization or persistent credentials |

Dependencies flow from daemon to runtime to registry. The registry also exposes the shared service contract to daemon. A separate adapter should not need to duplicate admission rules.

## Invariants for reviewers

1. Reserve all requested slots, CPU threads, RAM and device memory in one decision. Count starting and draining services against capacity.
2. Never start the same service twice while its previous launch or shutdown is unresolved.
3. A synchronous request owns a lease until the final response byte, error or cancellation. A render task holds its lease through archival. Dropping the lease releases concurrency.
4. Never terminate an externally managed process. For managed children, target only the handle created by the current daemon.
5. An unavailable device or ambiguous service state cannot justify another launch.
6. A registry revision is a complete snapshot. Stale editors must reload.
7. Authentication and request limits precede admission. No secret or prompt belongs in logs or dashboards.

See [ADR 0001](adr/0001-foundation.md) for the initial design, [ADR 0002](adr/0002-lifecycle-and-admission.md) for lease ownership and [ADR 0003](adr/0003-placement.md) for live placement. [ADR 0004](adr/0004-idle-workers.md) describes preemption and recovery.

[ADR 0005](adr/0005-render-leases.md) covers asynchronous render ownership and interrupted jobs.
[ADR 0006](adr/0006-media-protocols-and-workflow-retention.md) covers standalone speech and detection protocols, operator-reviewed ComfyUI workflow specifications and bounded archive retention.
[ADR 0007](adr/0007-distribution-and-supervision.md) covers deterministic release packaging, permissive dependency auditing and `systemd` cgroup supervision.

[ADR 0008](adr/0008-workflow-and-archive-integrity.md) covers workflow identity, dedicated ports and the archived state sent to clients.

[ADR 0016](adr/0016-dashboard-workers.md) describes owner commands and persistent thermal holds.
