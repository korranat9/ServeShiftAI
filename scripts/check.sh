#!/bin/sh
# Offline-capable after Cargo has cached all locked dependencies.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --locked
export SERVESHIFTAI_BIN="${CARGO_TARGET_DIR:-$PWD/target}/debug/serveshiftai"
case "$SERVESHIFTAI_BIN" in
    /*) ;;
    *) SERVESHIFTAI_BIN="$PWD/$SERVESHIFTAI_BIN" ;;
esac
python3 tests/gateway.py
python3 tests/test_library.py
python3 tests/test_maintenance.py
python3 scripts/audit_deps.py
