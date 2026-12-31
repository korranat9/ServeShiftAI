# 0002. Keep reservations through response completion and shutdown

Status: accepted

## Problem

The HTTP handler can return a streaming response while the upstream still
produces tokens. Releasing its slot at header time can let another job stop
a live model. Starting a child from each handler also races concurrent clients.

## Decision

A scheduler serializes short state transitions. Waiters receive a lease over
a one-shot channel. Only the scheduler can move a service into starting.
Launch and stop operations run outside the decision loop. The HTTP body owns
the lease for upstream responses. Its destructor signals release on completion
or cancellation. Synthetic non-streaming replies finish computation before
return. A failed delivery of a lease drops it via the same release path.

```mermaid
stateDiagram-v2
    [*] --> Cold
    Cold --> Starting: reserve every slot
    Starting --> Ready: probe succeeds
    Starting --> Error: launch or readiness fails
    Ready --> Draining: idle and unused
    Draining --> Cold: confirmed shutdown
    Draining --> Error: stop failed
    Ready --> Error: child exited
    Error --> Starting: new request after recoverable failure
```

## Scheduling policy

Each waiting request gains a priority point for every two seconds in queue.
Earlier arrival breaks equal scores. A capacity-blocked service applies backpressure
to lower-ranked new work. Reclaim idle reservations in least-recently-used
order, accounting for stops already in progress. A newly ready service gets
an opportunity to serve a waiting client before being evicted. No active
request can be displaced by priority. There is no suspended process migration.

## Failure boundary

Queue deadlines and startup deadlines are independent. A timed-out waiter
does not imply that a shared startup failed. Failed launches fail the current
waiting group. A later request may try again. Failed stops retain their slots.
SIGINT and SIGTERM stop admission and drain current work. Managed processes
must run in the foreground. The process backend probes a local port and cannot
authenticate the owner of a socket. It refuses a preoccupied port on cold start.
Recovery of an orphan from a hard crash is deferred. The registry persists
definitions only. In-flight requests must not be replayed on restart.

If the last waiting client leaves during startup, cancel the probe, stop the
owned child and hold the reservation until cleanup. An individual cancellation
cannot cancel another client's startup. New requests arriving during cleanup
wait for a fresh launch.
