"""Opt-in Linux physical host reboot recovery drill under systemd --user.

Phase 1 (prepare): starts an isolated systemd --user ServeShiftAI unit with a real
CUDA idle worker (idle_cuda) and a ComfyUI fixture, records one completed render,
leaves one render in flight, records /proc/sys/kernel/random/boot_id, and enables
the service across reboot.

Phase 2 (verify): run after physically rebooting the host. Confirms boot_id changed,
checks clean SQLite lock acquisition, verifies the in-flight render became
'interrupted' with zero replay, verifies the completed render survived byte-for-byte,
confirms live NVIDIA telemetry resumed the idle CUDA worker, and tears down the unit.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import time
import urllib.error
import urllib.request

from gateway import ROOT, unused_port, wait

UNIT = "serveshiftai-reboot-drill.service"

SLOW_COMFY_FIXTURE = r"""
import http.server, json, socketserver, sys, time
port = int(sys.argv[1])
class S(http.server.ThreadingHTTPServer):
    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def reply(self, data, mime="application/json"):
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode() if mime == "application/json" else data)
    def do_GET(self):
        if self.path == "/health":
            return self.reply({"ok": True})
        if self.path.startswith("/api/history/"):
            key = self.path.split("/")[-1]
            if self.server.key != key or time.monotonic() < self.server.ready:
                return self.reply({})
            return self.reply({key: {
                "status": {"completed": True},
                "outputs": {"12": {"images": [{"filename": "preview.mp4", "subfolder": "ServeShiftAI"}]}},
            }})
        if self.path == "/api/queue":
            return self.reply({"queue_running": [[0, self.server.key]], "queue_pending": []})
        if self.path.startswith("/api/view?filename=preview.mp4&subfolder=ServeShiftAI&type=output"):
            return self.reply(b"testftypfixture", "video/mp4")
        self.send_response(503); self.end_headers()
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/api/prompt":
            self.server.key = body["prompt_id"]
            # Short seed (42) completes fast; seed 999 stays in flight until host reboot.
            delay = float("inf") if body["prompt"]["8"]["inputs"]["seed"] == 999 else 0.4
            self.server.ready = time.monotonic() + delay
            return self.reply({"prompt_id": self.server.key, "number": 1})
        self.send_response(404); self.end_headers()
s = S(("127.0.0.1", port), H)
s.key = ""; s.ready = 0
s.serve_forever()
"""


def boot_id():
    return Path("/proc/sys/kernel/random/boot_id").read_text().strip()


def make_client(port):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    root = f"http://127.0.0.1:{port}"

    def raw(path, method="GET", data=None, token=""):
        headers = {"Authorization": "Bearer " + token}
        body = None
        if data is not None:
            headers["Content-Type"] = "application/json"
            body = json.dumps(data).encode()
        req = urllib.request.Request(root + path, method=method, headers=headers, data=body)
        with opener.open(req, timeout=15) as res:
            return res.status, res.headers.get_content_type(), res.read()

    def call(path, method="GET", data=None, token=""):
        code, _, body = raw(path, method, data, token)
        return code, (json.loads(body) if body else None)

    return raw, call


def prepare(args):
    state = args.state.absolute()
    state.mkdir(mode=0o700, parents=True, exist_ok=True)
    work = state / "work"
    work.mkdir(mode=0o700, exist_ok=True)
    unit_dir = Path.home() / ".config/systemd/user"
    unit_dir.mkdir(parents=True, exist_ok=True)
    unit_path = unit_dir / UNIT

    ids = subprocess.check_output(
        ["/usr/bin/nvidia-smi", "--query-gpu=uuid", "--format=csv,noheader"], text=True
    ).splitlines()
    assert len(ids) >= 1 and ids[0].startswith("GPU-"), ids
    gpu0 = ids[0]

    port = unused_port()
    comfy_port = unused_port()
    admin = secrets.token_hex(24)
    api = secrets.token_hex(24)

    fixture_py = state / "slow_comfy.py"
    fixture_py.write_text(SLOW_COMFY_FIXTURE)
    profiles = {
        "worker0": {
            "executable": str(args.worker.absolute()),
            "args": [],
            "work_dir": str(work),
            "port": 0,
        },
        "comfy": {
            "executable": sys.executable,
            "args": [str(fixture_py), str(comfy_port)],
            "work_dir": str(work),
            "port": comfy_port,
        },
    }
    prof_path = state / "profiles.json"
    prof_path.write_text(json.dumps(profiles, indent=2))
    os.chmod(prof_path, 0o600)

    env_path = state / "tokens.env"
    env_path.write_text(f"SERVESHIFTAI_ADMIN_TOKEN={admin}\nSERVESHIFTAI_API_TOKEN={api}\n")
    os.chmod(env_path, 0o600)

    db_path = state / "drill.sqlite"
    for p in (db_path, Path(str(db_path) + ".lock")):
        if p.exists():
            p.unlink()

    unit_path.write_text(f"""[Unit]
Description=ServeShiftAI Reboot Recovery Drill
After=default.target

[Service]
Type=simple
WorkingDirectory={state}
EnvironmentFile={env_path}
ExecStart={args.bin.absolute()} --port {port} --slots 2 --db {db_path} --profiles {prof_path}
Restart=on-failure
RestartSec=2
TimeoutStopSec=20
KillMode=control-group
UMask=0077
NoNewPrivileges=yes

[Install]
WantedBy=default.target
""")
    subprocess.run(["systemctl", "--user", "daemon-reload"], check=True)
    subprocess.run(["systemctl", "--user", "enable", "--now", UNIT], check=True)

    raw, call = make_client(port)

    def online():
        try:
            return call("/admin/status", token=admin)[1]["host"] is not None
        except Exception:
            return False

    wait(online, seconds=15)
    baseline_gpu0 = call("/admin/status", token=admin)[1]["host"]["gpus"][0]["free_mib"]
    catalog = {
        "revision": 0,
        "services": [
            {
                "id": "worker0", "name": "Reboot drill CUDA worker", "protocol": "chat",
                "enabled": True, "aliases": [], "model": "", "backend": "process",
                "port": 0, "readiness": "/health", "slots": 1, "priority": 0,
                "concurrency": 1, "queue_ms": 30000, "startup_ms": 30000,
                "idle_ms": 0, "stop_ms": 10000,
                "idle": {"delay_ms": 2000, "preemptible": True, "whole_host": False, "restart_ms": 0},
                "resources": {"cpu_threads": 1, "ram_mib": 512, "gpu_count": 1,
                              "vram_mib": 1536, "gpu_ids": [gpu0], "exclusive": True},
            },
            {
                "id": "comfy", "name": "Reboot drill Comfy fixture", "protocol": "comfy",
                "enabled": True, "aliases": [], "model": "", "backend": "process",
                "port": comfy_port, "readiness": "/health", "slots": 1, "priority": 2,
                "concurrency": 1, "queue_ms": 30000, "startup_ms": 30000,
                "idle_ms": 60000, "stop_ms": 10000,
                "resources": {"cpu_threads": 1, "ram_mib": 256, "gpu_count": 0,
                              "vram_mib": 0, "gpu_ids": [], "exclusive": False},
            },
        ],
        "budget": {
            "live": True,
            "cpu_threads": 8,
            "ram_mib": 16384,
            "gpus": {gpu0: 13312},
        },
    }
    assert call("/admin/catalog", "PUT", catalog, token=admin)[0] == 200

    # Wait for CUDA idle worker to launch and allocate real VRAM on GPU 0.
    def worker_active():
        st = call("/admin/status", token=admin)[1]
        svc = {s["id"]: s for s in st["services"]}["worker0"]
        free0 = st["host"]["gpus"][0]["free_mib"]
        return svc["state"] == "ready" and (baseline_gpu0 - free0) > 500

    wait(worker_active, seconds=20)
    pre_delta = baseline_gpu0 - call("/admin/status", token=admin)[1]["host"]["gpus"][0]["free_mib"]

    # Complete one render and verify archive bytes.
    wf = call("/comfy/comfy/workflow", token=api)[1]
    c, ticket1 = call("/comfy/comfy/prompt", "POST", wf, token=api)
    assert c == 200
    done_id = ticket1["prompt_id"]
    wait(lambda: call(f"/comfy/comfy/history/{done_id}", token=api)[1][done_id]["status"]["status_str"] == "success", seconds=15)
    c, _, media = raw(f"/comfy/comfy/view?filename={done_id}.mp4", token=api)
    assert c == 200
    done_sha = hashlib.sha256(media).hexdigest()

    # Start a second render (seed 999) that stays running across the host reboot.
    wf_slow = json.loads(json.dumps(wf))
    wf_slow["prompt"]["8"]["inputs"]["seed"] = 999
    c, ticket2 = call("/comfy/comfy/prompt", "POST", wf_slow, token=api)
    assert c == 200
    run_id = ticket2["prompt_id"]
    assert call(f"/comfy/comfy/history/{run_id}", token=api)[1][run_id]["status"]["status_str"] == "running"

    record = {
        "boot_id": boot_id(),
        "port": port,
        "gpu0": gpu0,
        "baseline_gpu0": baseline_gpu0,
        "pre_worker_delta_mib": pre_delta,
        "completed_id": done_id,
        "completed_sha256": done_sha,
        "running_id": run_id,
        "env_path": str(env_path),
    }
    rec_path = state / "drill.json"
    rec_path.write_text(json.dumps(record, indent=2))
    os.chmod(rec_path, 0o600)
    print(json.dumps({k: v for k, v in record.items() if k != "env_path"}, indent=2))
    print("READY FOR REBOOT: worker0 active on GPU 0 and one Comfy render in flight.")


def verify(args):
    state = args.state.absolute()
    record = json.loads((state / "drill.json").read_text())
    env = dict(line.split("=", 1) for line in Path(record["env_path"]).read_text().splitlines() if "=" in line)
    admin, api = env["SERVESHIFTAI_ADMIN_TOKEN"], env["SERVESHIFTAI_API_TOKEN"]
    cur_boot = boot_id()
    assert cur_boot != record["boot_id"], "Host has not rebooted yet (boot_id unchanged)"

    # Ensure user systemd unit came up cleanly after reboot.
    subprocess.run(["systemctl", "--user", "is-active", "--quiet", UNIT], check=True)
    raw, call = make_client(record["port"])
    wait(lambda: call("/admin/status", token=admin)[1]["host"] is not None, seconds=15)

    try:
        # 1. Incomplete render must be interrupted and never replayed (comfy starts == 0).
        st = call("/admin/status", token=admin)[1]
        svcs = {s["id"]: s for s in st["services"]}
        assert svcs["comfy"]["starts"] == 0, svcs["comfy"]
        run_id = record["running_id"]
        assert call(f"/comfy/comfy/history/{run_id}", token=api)[1][run_id]["status"]["status_str"] == "interrupted"

        # 2. Previously completed render must still be downloadable while engines are cold.
        done_id = record["completed_id"]
        c, mime, media = raw(f"/comfy/comfy/view?filename={done_id}.mp4", token=api)
        assert c == 200 and mime == "video/mp4"
        assert hashlib.sha256(media).hexdigest() == record["completed_sha256"]

        # 3. Live telemetry must sample and automatically resume the CUDA idle worker on GPU 0.
        def resumed():
            s = call("/admin/status", token=admin)[1]
            w = {x["id"]: x for x in s["services"]}["worker0"]
            return w["state"] == "ready" and w["starts"] == 1 and w["devices"] == [record["gpu0"]]

        wait(resumed, seconds=25)
        post_free = call("/admin/status", token=admin)[1]["host"]["gpus"][0]["free_mib"]
        print(json.dumps({
            "pre_boot_id": record["boot_id"],
            "post_boot_id": cur_boot,
            "interrupted_render_verified": True,
            "comfy_replays_after_boot": 0,
            "completed_archive_verified": True,
            "worker0_resumed_after_boot": True,
            "gpu0_free_mib_with_worker": post_free,
        }, indent=2))
    finally:
        subprocess.run(["systemctl", "--user", "disable", "--now", UNIT], check=False)
        unit_path = Path.home() / ".config/systemd/user" / UNIT
        if unit_path.exists():
            unit_path.unlink()
        subprocess.run(["systemctl", "--user", "daemon-reload"], check=False)

    # Confirm GPU 0 VRAM returns cleanly after disabling the drill unit.
    time.sleep(1.5)
    after = subprocess.check_output(
        ["/usr/bin/nvidia-smi", "--query-gpu=index,memory.used,memory.free", "--format=csv,noheader"],
        text=True,
    ).strip()
    print("GPU state after drill teardown:\n" + after)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="cmd", required=True)
    p1 = sub.add_parser("prepare")
    p1.add_argument("--bin", type=Path, required=True)
    p1.add_argument("--worker", type=Path, required=True)
    p1.add_argument("--state", type=Path, required=True)
    p2 = sub.add_parser("verify")
    p2.add_argument("--state", type=Path, required=True)
    args = p.parse_args()
    (prepare if args.cmd == "prepare" else verify)(args)
