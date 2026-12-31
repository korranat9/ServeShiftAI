# 0007. Deterministic packages, permissive dependencies and OS supervision

Status: accepted

## Context

Phase 4 prepares ServeShiftAI for repeatable self-hosted installation outside a
development checkout. Earlier ADRs deliberately kept process supervision within
a single foreground daemon using `setpriv --pdeathsig` and an inherited lock
file, leaving arbitrary descendant cleanup and boot-time recovery outside the
daemon itself.

## Decision

1. **Deterministic single-binary archives**: Package `serveshiftai` with
   `--release --locked`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`,
   `--remap-path-prefix` to exclude builder paths, UTC timestamps pinned to
   `SOURCE_DATE_EPOCH`, sorted archive members and zeroed gzip headers so
   repeated builds on the same toolchain produce identical SHA-256 checksums.
2. **Automated permissive dependency policy**: Enforce `unsafe_code = "forbid"`
   across all workspace crates and audit every resolved crate in `Cargo.lock`
   via `scripts/audit_deps.py` in CI and release workflows. Only permissive
   licenses compatible with Apache-2.0 distribution are permitted.
3. **Delegate process-tree containment and boot recovery to the OS supervisor**:
   Ship least-privilege `systemd` system and user units (`packaging/`) with
   `KillMode=control-group`, `UMask=0077`, `NoNewPrivileges=yes` and strict
   filesystem boundaries rather than building a second init system inside
   ServeShiftAI. Document explicit filesystem ownership so operator-approved
   launch profiles and workflow templates are never writable by the daemon user.

## Consequences

Running ServeShiftAI under a `systemd` cgroup guarantees that stopping,
restarting or crashing the service unit terminates detached grandchildren that
would otherwise outlive `setpriv --pdeathsig`. Direct non-supervised execution
retains the narrower single-child boundary described in
[ADR 0004](0004-idle-workers.md).

Binary reproducibility holds for identical Rust toolchain versions, target
platforms and `SOURCE_DATE_EPOCH`; cross-version compiler differences can still
change binary bytes. External inference engines, CUDA toolkits and model
weights remain operator-managed outside ServeShiftAI's package and license
boundary.
