# 0001. One daemon with explicit module boundaries

Status: accepted

## Context

This project targets a single host where resources are scarce, local engines vary and workloads can outlive HTTP handlers. Maintaining one queue per engine cannot enforce a shared capacity constraint.

## Decision

Use a Rust workspace, Tokio and Axum for HTTP and asynchronous lifecycle work, a single serialized admission authority and SQLite for the local registry. Keep operator launch profiles outside the mutable database. Embed HTML, CSS and JavaScript in the daemon for a single deployable binary. The dashboard consumes the same admin API available to local automation.

## Consequences

A serialized scheduler simplifies ordering, atomic allocation and concurrency tests. Slow startup and inference must run outside its decision loop. SQLite avoids a database server but restricts this design to one administrative writer. Static web assets avoid a second installation toolchain. A richer frontend can replace them behind the same API.

A distributed queue, per-engine sidecars and a cluster scheduler introduce more failure modes than the first use case requires. Revisit these choices only with measurements or a new deployment target.
