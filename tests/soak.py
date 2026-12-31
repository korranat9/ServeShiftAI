"""Opt-in, time-bounded gateway soak. Only starts a private simulated daemon."""
import argparse
import http.client
import json
import os
from pathlib import Path
import secrets
import subprocess
import time

from gateway import BINARY, unused_port, wait


def run(directory, seconds, interval):
    directory.mkdir(mode=0o700, parents=True, exist_ok=False)
    admin = secrets.token_hex(32)
    port = unused_port()

    def call(path, token, body=None, expected=200):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=8)
        try:
            conn.request("POST" if body else "GET", path, json.dumps(body) if body else None,
                         {"Authorization": "Bearer " + token, "Content-Type": "application/json"})
            res = conn.getresponse()
            if res.status != expected:
                raise RuntimeError(f"{path} returned {res.status}, expected {expected}")
            return json.loads(res.read())
        finally:
            conn.close()

    with (directory / "daemon.log").open("xb") as log:
        proc = subprocess.Popen([str(BINARY.absolute()), "--demo", "--port", str(port)],
                                cwd=directory, stdout=log, stderr=log,
                                env=dict(os.environ, SERVESHIFTAI_ADMIN_TOKEN=admin,
                                         SERVESHIFTAI_API_TOKEN=secrets.token_hex(32)))
        try:
            wait(lambda: proc.poll() is None and call("/health", "")["ok"])
            def account(action, **extra):
                return call("/admin/accounts", admin, dict(action=action, **extra))
            account("create", name="probe", role="client")
            call("/admin/grants", admin, dict(action="limit", name="probe", services=["demo"]))
            start = time.monotonic()
            count = 0
            with (directory / "samples.jsonl").open("x", buffering=1) as samples:
                while time.monotonic() - start < seconds:
                    key = account("issue", name="probe", scope="api")
                    answer = call("/v1/chat/completions", key["secret"],
                                  dict(model="demo-chat", messages=[dict(role="user", content="probe")]))
                    if not answer["choices"]:
                        raise RuntimeError("Missing completion")
                    call("/admin/status", key["secret"], expected=401)
                    account("revoke", name=key["id"])
                    call("/v1/models", key["secret"], expected=401)
                    status = call("/admin/status", admin)
                    if status["queue"] or any(s["active"] for s in status["services"]):
                        raise RuntimeError("Expected an idle gateway")
                    count += 1
                    elapsed = time.monotonic() - start
                    memory = Path(f"/proc/{proc.pid}/status")
                    rss = next((int(line.split()[1]) for line in memory.read_text().splitlines()
                                if line.startswith("VmRSS:")), None) if memory.exists() else None
                    print(json.dumps(dict(cycle=count, seconds=round(elapsed, 3), rss_kib=rss)), file=samples)
                    time.sleep(max(0, min(interval, seconds - elapsed)))
                print(json.dumps(dict(completed=True, cycles=count, seconds=seconds)), file=samples)
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--interval", type=int, default=30)
    args = parser.parse_args()
    if not (1 <= args.seconds <= 259200 and 1 <= args.interval <= args.seconds):
        parser.error("Choose a positive interval and a duration of at most 72 hours")
    run(args.directory, args.seconds, args.interval)
