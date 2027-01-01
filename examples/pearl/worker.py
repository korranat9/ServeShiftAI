"""Linux idle worker for an operator-supplied BzMiner binary. No daemon mode."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import threading
import time

stop = threading.Event()


def temperature(device):
    result = subprocess.check_output(
        ["/usr/bin/nvidia-smi", "-i", device, "--query-gpu=temperature.gpu",
         "--format=csv,noheader,nounits"], timeout=2, text=True,
    )
    value = int(result.strip())
    if not 0 < value < 120:
        raise ValueError("Missing GPU temperature")
    return value


cid = Path(f"worker-{os.getpid()}.cid")


def command(config, device):
    binary = Path(config["binary"])
    with binary.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != config["sha256"]:
            raise ValueError("Unexpected miner binary")
    wallet = Path(config["address_file"]).read_text().strip()
    if not re.fullmatch("bc1q[a-z0-9]{38}", wallet):
        raise ValueError("Expected a public Bitcoin receiving address")
    image = config["image"]
    if not re.fullmatch(r"ubuntu@sha256:[a-f0-9]{64}", image):
        raise ValueError("A pinned local Ubuntu image is required")
    # The shell exits on EOF from the supervisor. Docker then tears down
    # its PID namespace, including the miner. Bound even a broken attach.
    shell = 'exec 3<&0; cat <&3 >/dev/null & watcher=$!; "$@" & miner=$!; wait -n "$watcher" "$miner"'
    args = ["docker", "run", "--rm", "--pull=never", "-i", "--cidfile", str(cid),
            "--gpus", "device=" + device, "--cap-drop=ALL", "--read-only",
            "--security-opt=no-new-privileges", "--pids-limit=128", "--tmpfs",
            "/tmp:rw,nosuid,size=256m", "--workdir=/tmp", "--env=HOME=/tmp",
            "--log-driver=none", "--user", f"{os.getuid()}:{os.getgid()}",
            "--mount", f"type=bind,src={binary},dst=/miner,readonly", image,
            "/bin/bash", "-c", shell, "guard", "/usr/bin/timeout", "-s", "KILL", "1800"]
    worker = device[4:12]
    return args + ["/miner", "-a", "pearl", "-p", "stratum+ssl://asia-prl.2miners.com:11818",
                   "-w", wallet, "--worker", f"shift{worker}", "--nvidia", "--cpu", "0",
                   "--oc-reset", "false", "--set", "http_enabled=false", "--disable_udp",
                   "--no-watchdog", "--no-color", "--no-bandwidth-test", "--earnings-interval",
                   "0", "-o", "log", "--log-table-interval", "2000"]


def main():
    signal.signal(signal.SIGTERM, lambda *_: stop.set())
    device = os.environ["CUDA_VISIBLE_DEVICES"]
    if not re.fullmatch(r"GPU-[0-9a-fA-F-]{36}", device):
        raise ValueError("One physical GPU required")
    config = json.loads(Path("worker.json").read_text())
    limit = int(config.get("limit_c", 78))
    if not 50 <= limit <= 80:
        raise ValueError("Invalid temperature limit")
    directory = Path(config["state_dir"])
    lock = (directory / (device + ".lock")).open("a")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    pause = directory / (device + ".until")
    events = directory / (device + ".jsonl")

    def record(event, **data):
        with events.open("a") as stream:
            print(json.dumps(dict(ts=time.time(), event=event, **data)), file=stream)

    if pause.exists() and time.time() < float(pause.read_text()):
        return
    args = command(config, device)
    if temperature(device) > min(65, limit - 5) or stop.is_set():
        return
    child = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, env={"PATH": "/usr/bin:/bin",
                             "CUDA_VISIBLE_DEVICES": device})

    def observe():
        connected = False
        for line in child.stdout:
            if not connected and b"connected: yes" in line:
                connected = True
                record("connected")
            if b"share accepted" in line.lower():
                record("accepted")
            elif b"share rejected" in line.lower():
                record("rejected")

    try:
        record("launch", limit_c=limit)
        threading.Thread(target=observe, daemon=True).start()
        while child.poll() is None and not stop.wait(0.8):
            value = temperature(device)
            if value >= limit:
                pause.write_text(str(time.time() + 1800))
                record("thermal_pause", temp=value)
                break
    finally:
        child.stdin.close()
        try:
            child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            if cid.exists() and re.fullmatch("[a-f0-9]{64}", cid.read_text().strip()):
                subprocess.run(["docker", "kill", cid.read_text().strip()], timeout=3,
                               capture_output=True, check=False)
            child.wait(timeout=3)
        record("exit", code=child.returncode)
        cid.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
