# 0003. Separate measured availability from declared budgets

Status: accepted

## Context

A useful scheduler needs deterministic tests without hardware. Real hosts
also have unrelated clients, delayed allocations and device-specific limits.

## Decision

Keep budgets and service requirements in the versioned catalog. An optional
sampler reads host CPU and RAM with sysinfo. It invokes a fixed
`/usr/bin/nvidia-smi` query with a two-second timeout for NVIDIA devices.
Identity is the device UUID. A display index is only a UI convenience.
Missing optional sensors remain null. Sample approximately once per second.
Samples older than six seconds cannot authorize a live start.

Within the scheduler lock, subtract every reservation including startup and
drain from configured limits. In live mode also cap admission by idle thread
equivalents rounded down, available RAM and free memory per UUID. Leave 512 MiB
headroom for RAM and each GPU. Missing cards contribute zero. Debit simulated
work and launches that could be absent from the sample. A post-readiness
sample is assumed to include the resident allocation of a real backend.
Late allocations can violate this assumption.

Sort eligible devices by remaining memory then ID. Select the full count or
reserve nothing. Exclusive requests skip occupied cards. Project a subset of
reclaimable reservations under pressure, favoring idle entries. A projection
cannot start a replacement. Recheck capacity after shutdown. Pins and failed
stops retain capacity. A real process can free less than estimated.
External HTTP services are never signaled.

## Consequences

A live placement guides a cooperative CUDA child. External processes can race
any sample. CPU threads represent an estimate of spare capacity. Neither
cgroups nor process attribution are present. Generic idle work will require
verified release, hysteresis and a recovery record before enabling automatic
handoff. Keep the sampler independent of the lifecycle controller.
