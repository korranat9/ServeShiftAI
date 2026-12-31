#!/bin/sh
# Build a deterministic, path-remapped release archive and SHA-256 checksum.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(awk -F'"' '/^version = / { print $2; exit }' Cargo.toml)"
TARGET="$(rustc -vV | awk '/^host:/ { print $2 }')"
EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 1700000000)}"
OUT_DIR="${1:-$ROOT/dist}"
mkdir -p "$OUT_DIR"

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
CARGO_DIR="${CARGO_HOME:-$HOME/.cargo}"
REMAP="--remap-path-prefix=$ROOT=/serveshiftai --remap-path-prefix=$TARGET_DIR=/target --remap-path-prefix=$CARGO_DIR=/cargo --remap-path-prefix=$HOME=/home/builder"
export ZERO_AR_DATE=1
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }$REMAP"
export CFLAGS="${CFLAGS:+$CFLAGS }-ffile-prefix-map=$ROOT=/serveshiftai -ffile-prefix-map=$TARGET_DIR=/target -ffile-prefix-map=$CARGO_DIR=/cargo -ffile-prefix-map=$HOME=/home/builder"

cargo build --release --locked

BIN="${TARGET_DIR}/release/serveshiftai"
NAME="serveshiftai-${VERSION}-${TARGET}"
ARCHIVE="${OUT_DIR}/${NAME}.tar.gz"
SUMFILE="${ARCHIVE}.sha256"

python3 - "$ROOT" "$BIN" "$NAME" "$ARCHIVE" "$SUMFILE" "$EPOCH" <<'PY'
import gzip
import hashlib
import io
from pathlib import Path
import sys
import tarfile

root = Path(sys.argv[1])
binary = Path(sys.argv[2])
prefix = sys.argv[3]
archive = Path(sys.argv[4])
sumfile = Path(sys.argv[5])
epoch = int(sys.argv[6])

entries = [
    (binary, f"{prefix}/bin/serveshiftai", 0o755),
    (root / "LICENSE", f"{prefix}/LICENSE", 0o644),
    (root / "NOTICE", f"{prefix}/NOTICE", 0o644),
    (root / "README.md", f"{prefix}/README.md", 0o644),
    (root / "SECURITY.md", f"{prefix}/SECURITY.md", 0o644),
    (root / "packaging/serveshiftai.service", f"{prefix}/packaging/serveshiftai.service", 0o644),
    (root / "packaging/serveshiftai-user.service", f"{prefix}/packaging/serveshiftai-user.service", 0o644),
    (root / "packaging/serveshiftai.env.example", f"{prefix}/packaging/serveshiftai.env.example", 0o644),
    (root / "examples/demo.json", f"{prefix}/examples/demo.json", 0o644),
    (root / "examples/detection.yaml", f"{prefix}/examples/detection.yaml", 0o644),
]
for name in ["scripts/install.py", "scripts/maintenance.py", "scripts/snapshot.py",
             "scripts/activate_release.sh", "packaging/serveshiftai-persistent.service",
             "packaging/serveshiftai-backup.service", "packaging/serveshiftai-backup.timer",
             "docs/installation.md"]:
    entries.append((root / name, f"{prefix}/{name}", 0o755 if name.startswith("scripts/") else 0o644))
entries.sort(key=lambda item: item[1])

with archive.open("wb") as raw:
    with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for src, arcname, mode in entries:
                data = src.read_bytes()
                info = tarfile.TarInfo(name=arcname)
                info.size = len(data)
                info.mtime = epoch
                info.mode = mode
                info.uid = 0
                info.gid = 0
                info.uname = ""
                info.gname = ""
                tar.addfile(info, io.BytesIO(data))

h = hashlib.sha256()
with archive.open("rb") as f:
    for chunk in iter(lambda: f.read(1 << 20), b""):
        h.update(chunk)
digest = h.hexdigest()
sumfile.write_text(f"{digest}  {archive.name}\n")
print(f"{digest}  {archive}")
PY
