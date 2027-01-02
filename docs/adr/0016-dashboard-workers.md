# 0016 · Generic idle workloads and thermal holds

Accepted. Supersedes the program-specific rules in ADR 0015.

The existing scheduler owns placement and shutdown. It treats all idle programs
uniformly. No service ID prefix selects an application. Existing file profiles
are unchanged. Their owners manage the executable and program configuration.

The operator can enable command management with a host flag. Only a signed-in
owner can access command definitions. This is a host trust grant. File profiles
remain immutable through this route. The catalog includes scheduling policy,
while a separate SQLite table stores command definitions. Both use the same
revision. Pausing a worker and releasing its child precede command edits.
Full database backups include command definitions. Catalog exports omit them.

Real workers use exclusive GPUs. Dashboard commands are always interruptible
and require a thermal policy. Existing policies without thermal fields remain
valid. A cutoff or loss of telemetry stops the worker and records a deadline
for each affected physical GPU in SQLite. Idle work on unaffected devices
remains eligible. No process discovered through GPU telemetry is signalled.

On Linux with Docker and systemd cgroup v2, a trusted foreground supervisor
may supply a private Docker CID file named `worker-<supervisor-pid>.cid` in
its working directory. Only an exact matching scope is discounted in external
pressure calculations. The supervisor must shut down its own container.
