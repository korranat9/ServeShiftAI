# 0004. Own idle workers through explicit foreground profiles

Status: accepted

## Context

An operator may want to use quiet devices for interruptible batch work.
Requests can arrive while both GPUs have owners. Treating host memory as
a single number or killing a PID found in a GPU sample risks unrelated work.

## Decision

The registry stores an optional idle policy. A real worker references a
local port-zero profile, has no public routes, requires live exclusive GPUs
and runs in the foreground. The administrator selects interruptibility.
The scheduler starts the entire group after an uninterrupted period with
the same eligible devices. No worker starts while demand waits. Delay and
retry counters reset after daemon restart. Enabled state persists.

Scheduling projects the minimum necessary releases from an ordered list.
Draining entries come first, then interruptible workers, then unpinned
services. A protected worker is never chosen. Admissions are serialized.
A successful projection never frees the cards. Termination and a later GPU
sample must both complete before another placement can use those devices.
The incoming request must still pass admission. An unresponsive worker keeps
its reservation and child handle with a stop_failed error. Explicit pause or
daemon shutdown permits escalation after the configured timeout.

A foreground process inherits an open copy of the registry lock via standard
input. On Linux, util-linux setpriv requests SIGTERM on parent thread death
before replacing itself with the executable. A surviving cooperative child
holds the lock until exit. A second daemon must retry when the lock is busy.
A normal reboot frees file descriptors. The next launch loads the registry
and samples current resources before starting any live worker. The scheduler
never signals a process discovered in telemetry or reconstructed from a PID.

## Consequences

This design requires cooperative programs that keep stdin open and own their
GPU contexts directly. PID attribution for background workers does not extend
to separate containers, subprocess trees or daemonized executables. Programs
can close stdin or ignore a signal. A process left by a crash requires operator
inspection when its port, device or lock remains busy. There is no blind
adoption, migration or deletion of unknown workloads. Do not use this preview
for jobs that must survive administrator shutdown or process failure.

Activity in the web console records observed changes in that browser session.
A one-second poll can miss fast transitions. No request bodies are recorded.
