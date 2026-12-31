#!/usr/bin/env python3
"""Interactive local installer for the official ServeShiftAI release archives."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

VERSION = "1.0.0"
ROOT = Path(__file__).resolve().parent.parent
BASE = Path.home() / ".local/share/serveshiftai"
UNITS = Path.home() / ".config/systemd/user"


def fetch(url, limit):
    with urllib.request.urlopen(url, timeout=60) as response:
        data = response.read(limit + 1)
        if len(data) > limit or not response.url.startswith("https://"):
            raise ValueError("Invalid release response")
        return data


def download(dest, target):
    base = f"https://github.com/korranat9/ServeShiftAI/releases/download/v{VERSION}/"
    prefix = f"serveshiftai-{VERSION}-{target}"
    name = prefix + ".tar.gz"
    sums = fetch(base + "SHA256SUMS", 8192).decode().splitlines()
    data = fetch(base + name, 64 * 1024**2)
    if hashlib.sha256(data).hexdigest() + "  " + name not in sums:
        raise ValueError("Release checksum mismatch")
    archive = dest / name
    archive.write_bytes(data)
    with tarfile.open(archive) as tar:
        for item in tar:
            path = Path(item.name)
            if not item.isfile() or ".." in path.parts or path.parts[0] != prefix:
                raise ValueError("Unexpected package member")
            out = dest / path
            out.parent.mkdir(parents=True, exist_ok=True)
            with out.open("xb") as f:
                shutil.copyfileobj(tar.extractfile(item), f)
    binary = dest / prefix / "bin/serveshiftai"
    binary.chmod(0o700)
    return dest / prefix


def install(root, port, slots, demo, managed):
    binary = root / "bin/serveshiftai"
    if subprocess.check_output([binary, "--version"], text=True).strip() != "serveshiftai " + VERSION:
        raise ValueError("Unexpected binary version")
    if managed:
        for name in ("serveshiftai.service", "serveshiftai-backup.service", "serveshiftai-backup.timer"):
            if os.path.lexists(UNITS / name):
                raise SystemExit("An existing unit was found. Use the upgrade instructions.")
        subprocess.run(["systemctl", "--user", "show-environment"], stdout=subprocess.DEVNULL, check=True)
    BASE.mkdir(mode=0o700, parents=True)
    release = BASE / "releases" / VERSION
    release.mkdir(parents=True)
    shutil.copyfile(binary, release / "serveshiftai")
    (release / "serveshiftai").chmod(0o700)
    (BASE / "current").symlink_to("releases/" + VERSION)
    state = BASE / "state"
    state.mkdir()
    for name, value in (("profiles", {}), ("workflows", {}), ("packages", [])):
        (state / (name + ".json")).write_text(json.dumps(value))
    for name in ("snapshot.py", "activate_release.sh", "maintenance.py"):
        shutil.copyfile(root / "scripts" / name, BASE / name)
    (BASE / "activate_release.sh").chmod(0o700)
    url = f"http://localhost:{port}/"
    if managed:
        UNITS.mkdir(mode=0o700, parents=True, exist_ok=True)
        template = (root / "packaging/serveshiftai-persistent.service").read_text()
        unit = template.replace("8484", str(port)).replace("--slots 3", f"--slots {slots}")
        (state / "registry.sqlite").touch(mode=0o600)
        if demo:
            unit = unit.replace(" --db ", " --demo --db ")
        (UNITS / "serveshiftai.service").write_text(unit)
        for name in ("serveshiftai-backup.service", "serveshiftai-backup.timer"):
            shutil.copyfile(root / "packaging" / name, UNITS / name)
        subprocess.run(["systemctl", "--user", "daemon-reload"], check=True)
        subprocess.run(["systemctl", "--user", "enable", "--now",
                        "serveshiftai.service", "serveshiftai-backup.timer"], check=True)
        print("Complete admin setup immediately at", url)
        print("For startup before login, run loginctl enable-linger as this user.")
    else:
        launcher = BASE / "start.command"
        launcher.write_text('#!/bin/sh\nset -eu\numask 077\nunset SERVESHIFTAI_ADMIN_TOKEN SERVESHIFTAI_API_TOKEN\n'
                            'cd "$(dirname "$0")/state"\n'
                            'exec ../current/serveshiftai --profiles profiles.json --packages packages.json '
                            f'--workflows workflows.json --db registry.sqlite --port {port} --slots {slots}'
                            + (' --demo' if demo else '') + '\n')
        launcher.chmod(0o700)
        print("Start with", launcher, "and complete admin setup at", url)


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--yes", action="store_true")
    parser.add_argument("--demo", action="store_true")
    parser.add_argument("--foreground", action="store_true")
    parser.add_argument("--port", type=int, default=8484)
    parser.add_argument("--slots", type=int, default=3)
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    if os.getuid() == 0 or BASE.exists() or BASE.is_symlink():
        parser.error("Run as an unprivileged user on a fresh installation. Existing data is preserved.")
    managed = sys.platform == "linux" and not args.foreground
    print("ServeShiftAI", VERSION, "·", "Linux user service" if managed else "Foreground launcher")
    print("Destination", BASE)
    if not args.yes:
        args.port = int(input(f"Loopback port [{args.port}] ") or args.port)
        args.slots = int(input(f"Scheduler slots [{args.slots}] ") or args.slots)
        args.demo = args.demo or input("Include a simulated chat service? [y/N] ").lower() == "y"
        if input("Install now? [y/N] ").lower() != "y":
            return
    if not 1024 <= args.port <= 65535 or not 1 <= args.slots <= 128:
        parser.error("Use port 1024–65535 and 1–128 slots.")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", args.port))
    with tempfile.TemporaryDirectory() as work:
        root = ROOT
        if args.download:
            target = {("Linux", "x86_64"): "x86_64-unknown-linux-gnu",
                      ("Darwin", "arm64"): "aarch64-apple-darwin"}.get((platform.system(), platform.machine()))
            if not target:
                parser.error("No compatible official binary for this host.")
            root = download(Path(work), target)
        install(root, args.port, args.slots, args.demo, managed)


if __name__ == "__main__":
    main()
