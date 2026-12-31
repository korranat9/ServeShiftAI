"""Opt-in physical handoff test using a private two-card example directory.

Run only on an approved host with a reviewed basalt_pair.py profile and the
compiled grid worker. Starts real CUDA work and real inference. Never targets
a running gateway. Run with Python 3.10+ and a built daemon.
"""

import argparse
import base64
import zlib
import struct
import concurrent.futures
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import urllib.request
import urllib.error

from gateway import ADMIN, API, BINARY, unused_port, wait


def red_png():
    """Uniform RGB input with no file or network dependency."""
    def chunk(name, data):
        return (struct.pack(">I", len(data)) + name + data +
                struct.pack(">I", zlib.crc32(name + data)))

    size = 224
    raw = (bytes([0]) + bytes([255, 0, 0]) * size) * size
    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) +
           chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))
    return "data:image/png;base64," + base64.b64encode(png).decode()


def main(folder):
    config = json.loads((folder / "catalog.json").read_text())
    profiles = folder / "profiles.json"
    llm, *workers = config["services"]
    assert len(workers) == 2 and all(w["idle"]["preemptible"] for w in workers)
    assert llm["resources"]["gpu_count"] == 2 and config["budget"]["live"]
    llm["idle_ms"] = 3000
    for w in workers:
        w["enabled"] = True
        w["idle"]["delay_ms"] = 2500
    port = unused_port()
    root = f"http://127.0.0.1:{port}"
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def call(path, method="GET", data=None, token=ADMIN):
        req = urllib.request.Request(root + path, method=method,
            headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
            data=json.dumps(data).encode() if data is not None else None)
        with client.open(req, timeout=190) as response:
            raw = response.read()
            return json.loads(raw) if raw else None

    def status():
        return call("/admin/status")

    def state():
        return {s["id"]: s for s in status()["services"]}

    def memory():
        cards = status()["host"]["gpus"]
        return [card["free_mib"] for card in cards]

    def offsets():
        return [a - b for a, b in zip(baseline, memory(), strict=True)]

    def paired():
        rows = state()
        return all(rows[w["id"]]["state"] == "ready" for w in workers) and min(offsets()) > 700

    def ask(prompt):
        return call("/v1/chat/completions", "POST", {
            "model": "muse-1.5", "temperature": 0, "max_tokens": 192,
            "messages": [{"role": "user", "content": prompt}]}, API)

    def check_answer(result):
        answer = result["choices"][0]["message"]["content"].strip()
        assert "323" in answer, answer

    with tempfile.TemporaryDirectory() as tmp:
        daemon = subprocess.Popen([str(BINARY), "--port", str(port), "--profiles", str(profiles),
                                   "--db", str(Path(tmp) / "test.sqlite")],
            env=dict(os.environ, SERVESHIFTAI_ADMIN_TOKEN=ADMIN, SERVESHIFTAI_API_TOKEN=API))
        try:
            def online():
                try:
                    return status()["host"] is not None
                except urllib.error.URLError:
                    if daemon.poll() is not None:
                        raise RuntimeError("Daemon exited during startup")
                    return False
            wait(online, seconds=10)
            baseline = memory()
            assert min(baseline) >= 13500 and len(baseline) == 2
            assert all(g["utilization"] <= 10 and g["temperature"] < 65 and
                       g["compute_mib"] <= 256 for g in status()["host"]["gpus"])
            call("/admin/catalog", "PUT", config)
            wait(paired, seconds=20)
            print("Initial workers, allocated MiB", offsets(), flush=True)
            for w in workers:
                assert state()[w["id"]]["devices"] == w["resources"]["gpu_ids"]
            prompt = "What is 17 times 19? Reply with the number only."
            start = time.monotonic()
            def elapsed():
                return round(time.monotonic() - start, 3)
            with concurrent.futures.ThreadPoolExecutor(1) as executor:
                cold = executor.submit(ask, prompt)
                seen = set()
                while not cold.done() and elapsed() < 185:
                    rows = state()
                    phase = rows["muse"]["state"]
                    if phase in ("starting", "ready"):
                        assert all(rows[w["id"]]["state"] == "cold" for w in workers)
                        if "starting" not in seen:
                            assert max(offsets()) < 256, "Missing post-release sample"
                    if phase not in seen:
                        print("Muse", phase, "after", elapsed(), "s, delta MiB", offsets(), flush=True)
                        seen.add(phase)
                    time.sleep(.1)
                check_answer(cold.result())
                assert "starting" in seen
            print("Cold reply after", elapsed(), "s", flush=True)
            wait(lambda: min(offsets()) > 7000)
            assert len(set(state()["muse"]["devices"])) == 2
            print("Resident MiB", offsets(), flush=True)
            start = time.monotonic()
            check_answer(ask(prompt))
            print("Warm reply after", elapsed(), "s", flush=True)
            # Verify multimodal and SSE through the same warm reservation.
            content = [{"type": "text", "text": "What color is the image? One English word."},
                       {"type": "image_url", "image_url": {"url": red_png()}}]
            payload = dict(model="muse-1.5", stream=True, temperature=0, max_tokens=256,
                           messages=[dict(role="user", content=content)])
            req = urllib.request.Request(root + "/v1/chat/completions", method="POST",
                headers={"Authorization": "Bearer " + API, "Content-Type": "application/json"},
                data=json.dumps(payload).encode())
            pieces = []
            with client.open(req, timeout=120) as stream:
                assert stream.headers.get_content_type() == "text/event-stream"
                for line in stream:
                    if line.strip() == b"data: [DONE]":
                        break
                    if line.startswith(b"data: "):
                        for choice in json.loads(line[6:])["choices"]:
                            pieces.append(choice.get("delta", {}).get("content") or "")
                else:
                    raise AssertionError("Stream did not finish")
            assert "red" in "".join(pieces).lower()
            print("Vision and streaming passed", flush=True)
            assert state()["muse"]["starts"] == 1
            start = time.monotonic()
            wait(lambda: state()["muse"]["state"] == "draining", seconds=8)
            print("Draining at", elapsed(), "s", flush=True)
            wait(lambda: state()["muse"]["state"] == "cold" and max(offsets()) < 256, seconds=30)
            print("Verified release at", elapsed(), "s", flush=True)
            wait(paired, seconds=20)
            assert all(state()[w["id"]]["starts"] == 2 for w in workers)
            print("Both workers resumed at", elapsed(), "s", flush=True)
            # A third CUDA process is owned by the test, outside the daemon.
            # It must survive automatic yield of grid-0 on the same card.
            executable = json.loads(profiles.read_text())["grid-0"]["executable"]
            assert Path(executable).name == "idle_cuda", "Use the supplied idle_cuda worker"
            primary = workers[0]["resources"]["gpu_ids"][0]
            outsider = subprocess.Popen([executable], env={"CUDA_VISIBLE_DEVICES": primary})
            try:
                wait(lambda: state()["grid-0"]["state"] == "cold", seconds=8)
                time.sleep(3)
                assert outsider.poll() is None and state()["grid-0"]["starts"] == 2
                assert state()["grid-1"]["state"] == "ready"
                assert state()["grid-1"]["starts"] == 2 and min(offsets()) > 700
                print("External GPU 0 process and GPU 1 worker preserved", flush=True)
            finally:
                outsider.terminate()
                outsider.wait(timeout=8)
            wait(paired, seconds=12)
            assert state()["grid-0"]["starts"] == 3
            call("/admin/services/grid-0/stop", "POST")
            wait(lambda: offsets()[0] < 256)
            assert offsets()[1] > 700 and state()["grid-1"]["starts"] == 2
            call("/admin/services/grid-1/stop", "POST")
            wait(lambda: max(offsets()) < 256)
            print("Independent pause and cleanup passed", flush=True)
        except Exception:
            for item in (status()["services"] if daemon.poll() is None else []):
                print(item["id"], item["state"], item["error"], item["blocked_by"])
            raise
        finally:
            daemon.terminate()
            daemon.wait(timeout=40)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    main(parser.parse_args().folder.absolute())
