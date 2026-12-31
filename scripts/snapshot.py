"""Back up an initialized ServeShiftAI installation or restore to a new directory."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
from datetime import datetime, timezone

FILES = ("registry.sqlite", "profiles.json", "packages.json", "workflows.json")


def validate(db):
    if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
        raise ValueError("SQLite integrity check failed")
    if db.execute("PRAGMA foreign_key_check").fetchone():
        raise ValueError("Broken references")
    if db.execute("SELECT count(*) FROM people JOIN identities USING(name) "
                  "WHERE enabled AND role='owner'").fetchone()[0] != 1:
        raise ValueError("Expected one enabled installation owner")
    if not db.execute("SELECT services FROM catalog").fetchone():
        raise ValueError("Missing service catalog")


def checksums(folder):
    result = {}
    for name in FILES:
        path = folder / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Expected regular file: {name}")
        digest = hashlib.sha256()
        with path.open("rb") as f:
            for block in iter(lambda: f.read(1024 * 1024), b""):
                digest.update(block)
        result[name] = digest.hexdigest()
    return result


def copy_state(source, target, restore=False):
    if restore and checksums(source) != json.loads((source / "manifest.json").read_text()):
        raise ValueError("Snapshot does not match manifest")
    target.mkdir(mode=0o700)
    for name in FILES[1:]:
        data = (source / name).read_bytes()
        json.loads(data)
        (target / name).write_bytes(data)
    src = sqlite3.connect((source / FILES[0]).resolve().as_uri() + "?mode=ro", uri=True)
    dst = sqlite3.connect(target / FILES[0])
    try:
        src.backup(dst)
        validate(dst)
        with dst:
            dst.execute("DELETE FROM sessions")
    finally:
        src.close()
        dst.close()
    if not restore:
        (target / "manifest.json").write_text(json.dumps(checksums(target), indent=2))
    print(target)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["backup", "restore"])
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    target = args.destination
    if args.action == "backup":
        target.mkdir(mode=0o700, parents=True, exist_ok=True)
        used = sum(f.stat().st_size for f in target.glob("*/*") if f.is_file())
        required = sum((args.source / name).stat().st_size for name in FILES)
        if used + required > 16 * 1024**3 or shutil.disk_usage(target).free < required + 1024**3:
            parser.error("Insufficient space or 16 GiB snapshot budget reached. Archive older snapshots.")
        target /= datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    copy_state(args.source, target, args.action == "restore")
