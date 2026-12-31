"""Fixed operations for the private Linux user installation."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
import urllib.error
import uuid

BASE = Path(__file__).resolve().parent
STATE = BASE / "state"
BACKUPS = BASE / "backups"
UNIT = "serveshiftai.service"
REPO = "korranat9/ServeShiftAI"
SNAP = re.compile(r"[0-9]{8}T[0-9]{6}\.[0-9]{6}Z")


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True, timeout=105).stdout.strip()


def system(*args):
    return run("/usr/bin/systemctl", "--user", *args)


def snapshot():
    return Path(run(sys.executable, "-I", BASE / "snapshot.py", "backup", STATE, BACKUPS))


def version(value):
    if not re.fullmatch(r"[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}", value):
        raise ValueError("Invalid release")
    return tuple(map(int, value.split(".")))


def read(url, maximum):
    with urllib.request.urlopen(url, timeout=15) as response:
        if not response.url.startswith("https://"):
            raise ValueError("HTTPS required")
        body = response.read(maximum + 1)
        if len(body) > maximum:
            raise ValueError("Download too large")
        return body


def latest(current):
    info = json.loads(read(f"https://api.github.com/repos/{REPO}/releases/latest", 2**20))
    tag = info["tag_name"]
    if not tag.startswith("v") or info["draft"] or info["prerelease"]:
        raise ValueError("Expected stable release")
    return dict(latest=tag[1:], available=version(tag[1:]) > version(current))


def stage(target, current):
    if latest(current) != dict(latest=target, available=True):
        raise ValueError("Release changed")
    prefix = f"serveshiftai-{target}-x86_64-unknown-linux-gnu"
    name = prefix + ".tar.gz"
    url = f"https://github.com/{REPO}/releases/download/v{target}/"
    sums = read(url + "SHA256SUMS", 8192).decode().splitlines()
    archive = read(url + name, 64 * 1024**2)
    if hashlib.sha256(archive).hexdigest() + "  " + name not in sums:
        raise ValueError("Archive checksum mismatch")
    with tempfile.TemporaryDirectory(dir=BASE / "releases") as work:
        tmp = Path(work)
        package = tmp / "release.tar.gz"
        package.write_bytes(archive)
        with tarfile.open(package) as tar:
            member = tar.getmember(prefix + "/bin/serveshiftai")
            if not member.isfile() or not 0 < member.size <= 128 * 1024**2:
                raise ValueError("Unexpected binary")
            binary = tmp / "serveshiftai"
            binary.write_bytes(tar.extractfile(member).read())
        binary.chmod(0o700)
        if run(binary, "--version") != "serveshiftai " + target:
            raise ValueError("Version mismatch")
        dest = BASE / "releases" / target
        dest.mkdir(exist_ok=True)
        if dest.is_symlink():
            raise ValueError("Unsafe directory")
        if (dest / "serveshiftai").exists():
            if (dest / "serveshiftai").read_bytes() != binary.read_bytes():
                raise ValueError("Release conflict")
        else:
            os.link(binary, dest / "serveshiftai")


def inventory():
    rows = []
    for folder in sorted(BACKUPS.glob("*"), reverse=True):
        if SNAP.fullmatch(folder.name) and not folder.is_symlink() and (folder / "manifest.json").is_file():
            rows.append(dict(id=folder.name, size=sum(p.stat().st_size for p in folder.iterdir())))
    status = BASE / "job.json"
    return dict(backups=rows, job=json.loads(status.read_text()) if status.exists() else None)


def report(action, result):
    tmp = BASE / ("job-" + uuid.uuid4().hex)
    tmp.write_text(json.dumps(dict(action=action, result=result, time=int(time.time()))))
    tmp.replace(BASE / "job.json")


def ready(port):
    for _ in range(20):
        try:
            with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(
                    f"http://127.0.0.1:{port}/health", timeout=1) as response:
                if json.load(response)["ok"] and system("is-active", UNIT) == "active":
                    return True
        except (OSError, ValueError, subprocess.SubprocessError):
            pass
        time.sleep(1)
    return False


def restore(target, port):
    if not SNAP.fullmatch(target) or (BACKUPS / target).is_symlink():
        raise ValueError("Invalid backup")
    token = uuid.uuid4().hex
    incoming = BASE / ("restore-" + token)
    previous = BASE / ("previous-" + token)
    run(sys.executable, "-I", BASE / "snapshot.py", "restore", BACKUPS / target, incoming)
    snapshot()
    system("stop", UNIT)
    try:
        STATE.rename(previous)
        incoming.rename(STATE)
        system("start", UNIT)
        if not ready(port):
            raise RuntimeError("Restore failed health check")
    except Exception:
        system("stop", UNIT)
        if previous.exists():
            if STATE.exists():
                STATE.rename(BASE / ("failed-" + token))
            previous.rename(STATE)
        system("start", UNIT)
        raise


def main(action, target, current):
    if action == "list":
        return inventory()
    if action == "check":
        try:
            return latest(current)
        except urllib.error.HTTPError as error:
            if error.code == 404:
                return dict(available=False, latest=None)
            raise
    with (BASE / "maintenance.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if action == "backup":
            snapshot()
            report(action, "completed")
            return inventory()
        if action in ("install", "restore"):
            if action == "install":
                stage(target, current)
            elif not SNAP.fullmatch(target) or target not in [b["id"] for b in inventory()["backups"]]:
                raise ValueError("Unknown backup")
            port = int(os.environ.get("SERVESHIFTAI_PORT", "8484"))
            report(action, "scheduled")
            run("/usr/bin/systemd-run", "--user", "--collect", "--unit=serveshiftai-maintenance",
                "--property=UMask=0077", "--property=NoNewPrivileges=yes",
                sys.executable, "-I", str(Path(__file__).resolve()), "apply-" + action, target, str(port))
            return dict(scheduled=True)
        raise ValueError("Unknown operation")


def apply(action, target, port):
    time.sleep(2)
    with (BASE / "maintenance.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        try:
            if action == "restore":
                restore(target, port)
            elif action == "install":
                run(BASE / "activate_release.sh", target, str(port))
            else:
                raise ValueError("Unknown operation")
            report(action, "completed")
        except Exception:
            report(action, "failed")
            raise


if __name__ == "__main__":
    os.umask(0o077)
    op, value, arg = sys.argv[1:]
    if op.startswith("apply-"):
        apply(op[6:], value, int(arg))
    else:
        print(json.dumps(main(op, value, arg)))
