"""Opt-in Linux supervisor test verifying systemd cgroup cleanup of detached descendants.

Requires Linux with a running user systemd instance (systemd-run --user) and a built binary.
Starts only disposable synthetic processes owned by this test.
"""

import json
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import tempfile
import time
import urllib.request

from gateway import ADMIN, API, BINARY, unused_port, wait


CHILD_SCRIPT = r"""
import http.server, os, socketserver, subprocess, sys, time
port, marker = int(sys.argv[1]), sys.argv[2]
# Spawn a detached grandchild in a new session that ignores stdin closure.
grandchild = subprocess.Popen(
    [sys.executable, "-c", "import time; time.sleep(300)"],
    start_new_session=True,
    stdin=subprocess.DEVNULL,
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
with open(marker, "w") as f:
    f.write(f"{os.getpid()} {grandchild.pid}\n")

class S(http.server.ThreadingHTTPServer):
    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        if n: self.rfile.read(n)
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"id":"sup","object":"chat.completion","created":0,"model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}')

S(("127.0.0.1", port), H).serve_forever()
"""


def pid_alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


def main():
    if not sys.platform.startswith("linux"):
        raise SystemExit("This test requires Linux with systemd --user")
    unit = f"serveshiftai-sup-test-{secrets.token_hex(4)}"
    port = unused_port()
    upstream = unused_port()

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        child_py = tmp / "spawner.py"
        child_py.write_text(CHILD_SCRIPT)
        marker = tmp / "pids.txt"
        profiles = tmp / "profiles.json"
        profiles.write_text(json.dumps({
            "demo": {
                "executable": sys.executable,
                "args": [str(child_py), str(upstream), str(marker)],
                "port": upstream,
            }
        }))
        env_file = tmp / "tokens.env"
        env_file.write_text(f"SERVESHIFTAI_ADMIN_TOKEN={ADMIN}\nSERVESHIFTAI_API_TOKEN={API}\n")
        os.chmod(env_file, 0o600)

        # Launch ServeShiftAI as a transient systemd --user service with KillMode=control-group.
        subprocess.run([
            "systemd-run", "--user",
            f"--unit={unit}",
            "--property=KillMode=control-group",
            "--property=TimeoutStopSec=15",
            f"--property=EnvironmentFile={env_file}",
            str(BINARY),
            "--demo",
            "--port", str(port),
            "--db", str(tmp / "registry.sqlite"),
            "--profiles", str(profiles),
        ], check=True)

        client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        root = f"http://127.0.0.1:{port}"

        def call(path, method="GET", data=None, token=API):
            headers = {"Authorization": "Bearer " + token}
            body = None
            if data is not None:
                headers["Content-Type"] = "application/json"
                body = json.dumps(data).encode()
            req = urllib.request.Request(root + path, method=method, headers=headers, data=body)
            with client.open(req, timeout=10) as res:
                raw = res.read()
                return res.status, json.loads(raw) if raw else None

        grandchild_pid = None
        try:
            def ready():
                try:
                    return call("/health")[0] == 200
                except Exception:
                    return False
            wait(ready, seconds=10)
            cat = call("/admin/status", token=ADMIN)[1]["catalog"]
            cat["services"][0].update(backend="process", port=upstream, idle_ms=60000)
            assert call("/admin/catalog", "PUT", cat, token=ADMIN)[0] == 200
            code, _ = call("/v1/chat/completions", "POST", {
                "model": "demo-chat",
                "messages": [{"role": "user", "content": "ping"}],
            })
            assert code == 200
            wait(lambda: marker.exists(), seconds=5)
            child_pid, grandchild_pid = map(int, marker.read_text().strip().split())
            assert pid_alive(child_pid) and pid_alive(grandchild_pid)
            print(f"Running under systemd unit {unit}: child={child_pid}, detached grandchild={grandchild_pid}", flush=True)

            # Stop the systemd service unit: KillMode=control-group must terminate BOTH child and detached grandchild.
            subprocess.run(["systemctl", "--user", "stop", f"{unit}.service"], check=True)
            wait(lambda: not pid_alive(child_pid) and not pid_alive(grandchild_pid), seconds=10)
            print("OK: systemd KillMode=control-group terminated both direct child and detached grandchild.", flush=True)
        finally:
            subprocess.run(["systemctl", "--user", "stop", f"{unit}.service"], check=False,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run(["systemctl", "--user", "reset-failed", f"{unit}.service"], check=False,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            if grandchild_pid and pid_alive(grandchild_pid):
                try:
                    os.kill(grandchild_pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass


if __name__ == "__main__":
    main()
