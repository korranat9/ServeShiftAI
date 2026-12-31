# 0005. Track a render beyond submission

Status: accepted

## Context

ComfyUI returns a ticket before it runs a graph. Releasing a reservation at
that response would let a queued service evict the process mid-render.

## Decision

A service declares its protocol in the same catalog snapshot as its aliases.
The default preserves existing catalogs. The scheduler checks the protocol
and alias together before admitting a request. Chat, stateless Responses and
Embeddings keep the existing response-stream lifetime.

A dedicated single-job ComfyUI worker accepts one reviewed graph. The daemon
generates the prompt ID, journals it in SQLite and transfers the lease to an
independent task before the upstream POST. The task retains it through history
polling and MP4 retrieval. A client may disconnect and later look up that ID.
Only the matching prompt can be interrupted. The gateway publishes numeric
progress and completion events. The worker remains private.

A separate SQLite connection handles media outside the scheduler lock. The
terminal state and video commit in one update. No gateway job record contains
the graph, text or credentials. On restart, incomplete entries become
interrupted. Automatic replay could duplicate expensive work.

## Consequences

The gateway retains a reservation if it loses contact with an engine whose
state is unknown. An operator must investigate an unreachable worker. Use a
dedicated managed foreground process with parent-death protection on Linux.
An external server may continue independently after a crash. Verify its queue
before resuming. This is a single trust domain. The operator manages retention
of the registry, engine outputs, caches and logs.
