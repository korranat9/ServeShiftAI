# Contributor and agent guide

Scope: the whole repository. Read README.md, docs/architecture.md and the relevant item in docs/roadmap.md. Use English throughout the repository.

## Parallel work

- Assign one owner to each changed boundary before editing. Declare affected paths, public contracts and intended tests in the issue or task.
- Registry work stays in crates/registry. Runtime work stays in crates/runtime. Protocol and auth work stays in crates/daemon. UI work stays in web. Cross-cutting validation lives in tests.
- Agree on JSON fields, Rust types, failure states and migration rules first. One integrator owns workspace manifests, Cargo.lock, interface changes and release notes.
- Prefer separate branches or worktrees. Never discard a collaborator's changes. Review the actual diff and test the integrated tree.
- Leave a handoff with scope, commands, evidence, untested assumptions and the next useful action. Keep machine-specific data out of handoffs.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --locked
python3 tests/gateway.py
```

Do not require GPUs, administrator privileges or a live model for default tests. Never touch unrelated processes or start background jobs by default. Add an ADR for boundary changes. Mark acceptance items complete only with reproducible evidence.
