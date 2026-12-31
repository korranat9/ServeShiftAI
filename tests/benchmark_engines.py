"""Opt-in benchmark separating gateway proxy overhead from real engine inference latency.

Runs warm alternating direct-to-engine and through-gateway requests on real local backends
(E5 embeddings, RT-DETR detection, MakHamTTS speech) so gateway overhead and model inference
time are reported separately. Never modifies any running daemon.
"""

import argparse
import concurrent.futures
import http.client
import secrets
import base64
import json
import math
import os
from pathlib import Path
import statistics
import struct
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import zlib

from gateway import ADMIN, API, BINARY, ROOT, unused_port, wait


def sample_png_uri(size=256):
    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))
    raw = (bytes([0]) + bytes([30, 120, 200]) * size) * size
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
    return "data:image/png;base64," + base64.b64encode(png).decode()


def summarize(samples):
    ordered = sorted(samples)
    return {
        "n": len(samples),
        "median_ms": round(statistics.median(samples), 3),
        "p95_ms": round(ordered[math.ceil(len(ordered) * 0.95) - 1], 3),
    }


def mixed_sessions(port, workloads, seconds):
    """Run paired GPU and CPU requests through independent restricted sessions."""
    def request(path, body, credential, scheme="Bearer", expected=200):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
        try:
            conn.request("POST", path, json.dumps(body), {
                "Content-Type": "application/json", "Authorization": scheme + " " + credential})
            response = conn.getresponse()
            data = response.read()
            if response.status != expected:
                raise RuntimeError(f"{path} returned {response.status}, expected {expected}")
            return data
        finally:
            conn.close()

    sessions = []
    for name in ("e5", "detect", "speech"):
        password = secrets.token_hex(24)
        request("/admin/accounts", dict(action="create", name=name, role="client"), ADMIN)
        request("/admin/accounts", dict(action="password", name=name, password=password), ADMIN)
        request("/admin/grants", dict(action="limit", name=name, services=[name]), ADMIN)
        signed = request("/auth/login", dict(action="login", name=name, password=password), "")
        sessions.append(json.loads(signed)["session"])

    def sample(i):
        _, _, path, payload, _, _ = workloads[i]
        start = time.monotonic()
        data = request(path, payload, sessions[i], "Session")
        if i == 0:
            valid = len(json.loads(data)["data"][0]["embedding"]) == 384
        elif i == 1:
            valid = isinstance(json.loads(data)["data"], list)
        else:
            valid = data.startswith(b"RIFF") and data[8:12] == b"WAVE" and len(data) > 44
        if not valid:
            raise RuntimeError(f"Invalid response from {path}")
        return 1000 * (time.monotonic() - start)

    for i, (_, _, path, payload, _, _) in enumerate(workloads):
        request(path, payload, sessions[(i+1) % 3], "Session", 404)
    samples = [[], [], []]
    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as executor:
        cold = list(executor.map(sample, range(3)))
        start = time.monotonic()
        while time.monotonic() - start < seconds:
            for series, latency in zip(samples, executor.map(sample, range(3))):
                series.append(latency)
            time.sleep(min(1, max(0, seconds - (time.monotonic() - start))))
    for i, (_, _, path, payload, _, _) in enumerate(workloads):
        request("/admin/me", {"action": "logout"}, sessions[i])
        request(path, payload, sessions[i], "Session", 401)
    print(json.dumps({w[0]: dict(cold_ms=round(cold[i], 2), **summarize(samples[i]))
                      for i, w in enumerate(workloads)}, indent=2))


def main(args):
    media = args.media.absolute()
    py = media / "venv/bin/python"
    ids = subprocess.check_output(
        ["/usr/bin/nvidia-smi", "--query-gpu=uuid", "--format=csv,noheader"], text=True
    ).splitlines()
    p_gw = unused_port()
    p_e5 = unused_port()
    p_det = unused_port()
    p_tts = unused_port()

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        work = tmp / "work"
        work.mkdir(mode=0o700)
        profiles = {
            "e5": {
                "executable": str(py),
                "args": [str(ROOT / "examples/embeddings.py"), "--port", str(p_e5),
                         "--weights", str(media / "e5")],
                "work_dir": str(work), "port": p_e5,
            },
            "detect": {
                "executable": str(py),
                "args": [str(ROOT / "examples/detect.py"), "--port", str(p_det),
                         "--weights", str(media / "detector")],
                "work_dir": str(work), "port": p_det,
            },
            "speech": {
                "executable": str(py),
                "args": [str(ROOT / "examples/speech.py"), "--port", str(p_tts),
                         "--weights", str(media / "speech")],
                "work_dir": str(work), "port": p_tts,
            },
        }
        shared = dict(backend="process", readiness="/health", slots=1, concurrency=1,
                      queue_ms=120000, startup_ms=90000, stop_ms=15000, idle_ms=60000)
        catalog = {
            "revision": 0,
            "services": [
                {**shared, "id": "e5", "name": "E5", "protocol": "embeddings", "enabled": True,
                 "port": p_e5, "priority": 2, "model": "multilingual-e5-small", "aliases": ["e5-small"],
                 "resources": dict(cpu_threads=2, ram_mib=4096, gpu_count=1, vram_mib=2048,
                                   gpu_ids=[ids[0]], exclusive=False)},
                {**shared, "id": "detect", "name": "RT-DETR", "protocol": "detection", "enabled": True,
                 "port": p_det, "priority": 2, "model": "rtdetr-r18vd", "aliases": ["rtdetr-r18vd"],
                 "resources": dict(cpu_threads=2, ram_mib=4096, gpu_count=1, vram_mib=2048,
                                   gpu_ids=[ids[1]], exclusive=False)},
                {**shared, "id": "speech", "name": "MakHamTTS", "protocol": "speech", "enabled": True,
                 "port": p_tts, "priority": 2, "model": "makham-tts", "aliases": ["makham-tts"],
                 "resources": dict(cpu_threads=2, ram_mib=1024, gpu_count=0, vram_mib=0,
                                   gpu_ids=[], exclusive=False)},
            ],
            "budget": {"live": True, "cpu_threads": 12, "ram_mib": 32768,
                       "gpus": {ids[0]: 14336, ids[1]: 14336}},
        }
        prof_path = tmp / "profiles.json"
        prof_path.write_text(json.dumps(profiles))
        daemon = subprocess.Popen(
            [str(BINARY), "--port", str(p_gw), "--slots", "3",
             "--profiles", str(prof_path), "--db", str(tmp / "bench.sqlite")],
            env=dict(os.environ, SERVESHIFTAI_ADMIN_TOKEN=ADMIN, SERVESHIFTAI_API_TOKEN=API),
        )
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}))

        def post(url, payload, token=None):
            headers = {"Content-Type": "application/json"}
            if token:
                headers["Authorization"] = "Bearer " + token
            req = urllib.request.Request(url, method="POST", headers=headers,
                                         data=json.dumps(payload).encode())
            t0 = time.perf_counter_ns()
            with client.open(req, timeout=120) as res:
                body = res.read()
                assert res.status == 200, res.status
            return (time.perf_counter_ns() - t0) / 1e6, len(body)

        try:
            def online():
                try:
                    req = urllib.request.Request(f"http://127.0.0.1:{p_gw}/admin/status",
                                                 headers={"Authorization": "Bearer " + ADMIN})
                    with client.open(req, timeout=5) as r:
                        return json.loads(r.read())["host"] is not None
                except urllib.error.URLError:
                    return False
            wait(online, seconds=15)
            req = urllib.request.Request(
                f"http://127.0.0.1:{p_gw}/admin/catalog", method="PUT",
                headers={"Authorization": "Bearer " + ADMIN, "Content-Type": "application/json"},
                data=json.dumps(catalog).encode(),
            )
            with client.open(req, timeout=10) as r:
                assert r.status == 200

            workloads = [
                ("embeddings_e5_gpu0", p_e5, "/v1/embeddings",
                 {"model": "e5-small", "input": ["query: quiet river at dawn", "passage: wooden boat on the river"]},
                 {"model": "multilingual-e5-small", "input": ["query: quiet river at dawn", "passage: wooden boat on the river"]},
                 20),
                ("detection_rtdetr_gpu1", p_det, "/v1/detections",
                 {"model": "rtdetr-r18vd", "image": sample_png_uri(256), "threshold": 0.5},
                 {"model": "rtdetr-r18vd", "image": sample_png_uri(256), "threshold": 0.5},
                 20),
                ("speech_makham_cpu", p_tts, "/v1/audio/speech",
                 {"model": "makham-tts", "input": os.environ.get("SERVESHIFTAI_SPEECH_SAMPLE", "123"), "voice": "female", "response_format": "wav"},
                 {"model": "makham-tts", "input": os.environ.get("SERVESHIFTAI_SPEECH_SAMPLE", "123"), "voice": "female", "response_format": "wav"},
                 10),
            ]
            if args.mixed_seconds:
                mixed_sessions(p_gw, workloads, args.mixed_seconds)
                return
            results = {}
            for name, up_port, path, gw_body, dir_body, pairs in workloads:
                cold_ms, _ = post(f"http://127.0.0.1:{p_gw}{path}", gw_body, API)
                # One extra warm-up to settle CUDA caches/JIT before pairing.
                post(f"http://127.0.0.1:{up_port}{path}", dir_body)
                direct_ms, gateway_ms = [], []
                for _ in range(pairs):
                    d, _ = post(f"http://127.0.0.1:{up_port}{path}", dir_body)
                    g, _ = post(f"http://127.0.0.1:{p_gw}{path}", gw_body, API)
                    direct_ms.append(d)
                    gateway_ms.append(g)
                d_stat = summarize(direct_ms)
                g_stat = summarize(gateway_ms)
                results[name] = {
                    "cold_ms": round(cold_ms, 2),
                    "direct": d_stat,
                    "gateway": g_stat,
                    "overhead_median_ms": round(g_stat["median_ms"] - d_stat["median_ms"], 3),
                }
            print(json.dumps(results, indent=2))
        finally:
            daemon.terminate()
            daemon.wait(timeout=30)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--media", type=Path, required=True)
    parser.add_argument("--mixed-seconds", type=int, default=0,
                        help="Exercise three restricted sessions concurrently for up to one hour")
    args = parser.parse_args()
    if not 0 <= args.mixed_seconds <= 3600:
        parser.error("Duration must be between 0 and 3600 seconds")
    main(args)
