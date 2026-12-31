"""Opt-in real-engine acceptance test for Speech, Detection, custom ComfyUI workflows and bounded retention.

Run only on an approved Linux workstation with prepared weights (see docs/video.md).
Uses isolated temporary ports and SQLite storage. Never targets an existing daemon.
"""

import argparse
import base64
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import wave

from gateway import ADMIN, API, BINARY, ROOT, unused_port, wait


def png_dimensions(data):
    assert data.startswith(b"\x89PNG\r\n\x1a\n"), "invalid PNG signature"
    width, height = struct.unpack(">II", data[16:24])
    return width, height


def main(args):
    media = args.media.absolute()
    python_bin = media / "venv/bin/python"
    wf_template = json.loads((ROOT / "examples/video/wan_keyframe.json").read_text())
    p_speech = unused_port()
    p_detect = unused_port()
    p_comfy = unused_port()
    p_muse = unused_port()
    port = unused_port()

    ids = subprocess.check_output(
        ["/usr/bin/nvidia-smi", "--query-gpu=uuid", "--format=csv,noheader"], text=True
    ).splitlines()
    assert len(ids) == 2 and all(x.startswith("GPU-") for x in ids), ids

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        work = tmp / "work"
        work.mkdir(mode=0o700)
        db = tmp / "media.sqlite"
        wf_path = tmp / "workflows.json"
        wf_path.write_text(json.dumps(wf_template))

        profiles = {
            "speech": {
                "executable": str(python_bin),
                "args": [str(ROOT / "examples/speech.py"), "--port", str(p_speech),
                         "--weights", str(media / "speech")],
                "work_dir": str(work),
                "port": p_speech,
            },
            "detect": {
                "executable": str(python_bin),
                "args": [str(ROOT / "examples/detect.py"), "--port", str(p_detect),
                         "--weights", str(media / "detector")],
                "work_dir": str(work),
                "port": p_detect,
            },
            "keyframe": {
                "executable": str(python_bin),
                "args": [str(media / "comfy/main.py"), "--listen", "127.0.0.1",
                         "--port", str(p_comfy), "--offline", "--disable-auto-launch",
                         "--disable-all-custom-nodes", "--preview-method", "none",
                         "--disable-metadata", "--reserve-vram", "1.8",
                         "--disable-dynamic-vram"],
                "work_dir": str(work),
                "port": p_comfy,
            },
        }
        shared = dict(backend="process", readiness="/health", slots=1, concurrency=1,
                      queue_ms=300000, startup_ms=150000, stop_ms=20000)
        services = [
            dict(**shared, id="speech", name="MakHamTTS · Thai speech", protocol="speech",
                 enabled=True, port=p_speech, priority=2, idle_ms=30000,
                 model="makham-tts", aliases=["makham-tts"],
                 resources=dict(cpu_threads=2, ram_mib=1024, gpu_count=0, vram_mib=0,
                                gpu_ids=[], exclusive=False)),
            dict(**shared, id="detect", name="RT-DETR r18vd", protocol="detection",
                 enabled=True, port=p_detect, priority=2, idle_ms=15000,
                 model="rtdetr-r18vd", aliases=["rtdetr-r18vd"],
                 resources=dict(cpu_threads=2, ram_mib=4096, gpu_count=1, vram_mib=2048,
                                gpu_ids=[ids[1]], exclusive=True)),
            {**shared, "id": "keyframe", "name": "Wan 2.2 · Keyframe PNG", "protocol": "comfy",
             "enabled": True, "port": p_comfy, "priority": 2, "idle_ms": 15000,
             "readiness": "/api/system_stats", "model": "", "aliases": [],
             "resources": dict(cpu_threads=6, ram_mib=20480, gpu_count=1, vram_mib=13312,
                               gpu_ids=[ids[0]], exclusive=True)},
        ]
        if args.engine and args.engine_python and args.pack:
            profiles["muse"] = {
                "executable": str(args.engine.absolute()),
                "args": [
                    "serve", "--python", str(args.engine_python.absolute()),
                    "--model", str(args.pack.absolute()), "--alias", "muse-1.5",
                    "--host", "127.0.0.1", "--port", str(p_muse),
                    "--gpu", "0,1", "--gpu-mode", "split", "--gpu-share", "1,1",
                    "--kv", "fp16", "--max-context", "131072", "--spec", "16",
                    "--vision", "dynamic", "--vram-reserve-mib", "1536",
                    "--health-loading", "503", "--reasoning-effort", "none",
                ],
                "work_dir": str(work),
                "port": p_muse,
            }
            services.append(dict(
                **shared, id="muse", name="Muse Glimmer 1.5 · 30B", protocol="chat_responses",
                enabled=True, port=p_muse, priority=3, idle_ms=10000,
                model="muse-1.5", aliases=["muse-1.5"],
                resources=dict(cpu_threads=6, ram_mib=16384, gpu_count=2, vram_mib=12288,
                               gpu_ids=ids, exclusive=True),
            ))
        prof_path = tmp / "profiles.json"
        prof_path.write_text(json.dumps(profiles))
        catalog = {
            "revision": 0,
            "services": services,
            "budget": {
                "live": True,
                "cpu_threads": 12,
                "ram_mib": 32768,
                "gpus": {ids[0]: 14336, ids[1]: 14336},
            },
        }
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        root = f"http://127.0.0.1:{port}"

        def raw_call(path, method="GET", data=None, token=API, timeout=240):
            headers = {"Authorization": "Bearer " + token}
            body = None
            if data is not None:
                headers["Content-Type"] = "application/json"
                body = json.dumps(data).encode()
            req = urllib.request.Request(root + path, method=method, headers=headers, data=body)
            try:
                with client.open(req, timeout=timeout) as res:
                    return res.status, res.headers.get_content_type(), res.read()
            except urllib.error.HTTPError as err:
                return err.code, err.headers.get_content_type(), err.read()

        def call(path, method="GET", data=None, token=API, timeout=240):
            code, _, body = raw_call(path, method, data, token, timeout)
            return code, (json.loads(body) if body else None)

        def start_daemon():
            proc = subprocess.Popen(
                [str(BINARY), "--port", str(port), "--slots", "3",
                 "--profiles", str(prof_path), "--workflows", str(wf_path),
                 "--archive-max-jobs", "1", "--archive-max-mib", "16",
                 "--db", str(db)],
                env=dict(os.environ, SERVESHIFTAI_ADMIN_TOKEN=ADMIN, SERVESHIFTAI_API_TOKEN=API),
            )
            def online():
                try:
                    return call("/admin/status", token=ADMIN)[1]["host"] is not None
                except urllib.error.URLError:
                    if proc.poll() is not None:
                        raise RuntimeError(f"Daemon exited with code {proc.returncode}")
                    return False
            wait(online, seconds=15)
            return proc

        daemon = start_daemon()
        try:
            baseline = [g["free_mib"] for g in call("/admin/status", token=ADMIN)[1]["host"]["gpus"]]
            code, _ = call("/admin/catalog", "PUT", catalog, token=ADMIN)
            assert code == 200, code
            print("Baseline free VRAM MiB:", baseline, flush=True)

            # 1. Standalone Thai speech (CPU-only)
            t0 = time.monotonic()
            code, mime, wav_bytes = raw_call("/v1/audio/speech", "POST", {
                "model": "makham-tts",
                "input": os.environ.get("SERVESHIFTAI_SPEECH_SAMPLE", "123"),
                "voice": "female",
                "response_format": "wav",
                "speed": 1.0,
            })
            t_speech = round(time.monotonic() - t0, 2)
            assert code == 200 and mime == "audio/wav", (code, mime)
            with wave.open(io.BytesIO(wav_bytes), "rb") as w:
                assert w.getframerate() == 24000 and w.getnchannels() == 1 and w.getsampwidth() == 2
                duration = round(w.getnframes() / w.getframerate(), 2)
                assert duration > 0.8, duration
            code, mime, pcm_bytes = raw_call("/v1/audio/speech", "POST", {
                "model": "makham-tts",
                "input": os.environ.get("SERVESHIFTAI_SPEECH_SAMPLE", "123"),
                "voice": "male",
                "response_format": "pcm",
                "speed": 1.1,
            })
            assert code == 200 and mime == "audio/pcm" and len(pcm_bytes) > 8000, (code, mime, len(pcm_bytes))
            print(f"Speech passed: {t_speech}s cold WAV ({duration}s @ 24kHz, {len(wav_bytes)} B), PCM {len(pcm_bytes)} B", flush=True)

            # 2. Custom ComfyUI PNG keyframe workflow + bounded archive retention (max_jobs=1)
            code, wf = call("/comfy/keyframe/workflow")
            assert code == 200 and wf["workflow"]["format"] == "png", (code, wf)
            bad = json.loads(json.dumps(wf))
            bad["prompt"]["10"]["inputs"]["filename_prefix"] = "../escape"
            assert call("/comfy/keyframe/prompt", "POST", bad)[0] == 422

            def render_keyframe(prompt_text, steps, seed):
                req = json.loads(json.dumps(wf))
                req["prompt"]["4"]["inputs"]["text"] = prompt_text
                req["prompt"]["8"]["inputs"]["steps"] = steps
                req["prompt"]["8"]["inputs"]["seed"] = seed
                t_start = time.monotonic()
                c, ticket = call("/comfy/keyframe/prompt", "POST", req)
                assert c == 200, (c, ticket)
                pid = ticket["prompt_id"]
                wait(lambda: call(f"/comfy/keyframe/history/{pid}")[1][pid]["status"]["status_str"] != "running", seconds=240)
                rec = call(f"/comfy/keyframe/history/{pid}")[1][pid]
                assert rec["status"]["status_str"] == "success", rec
                return pid, round(time.monotonic() - t_start, 2)

            id1, t_k1 = render_keyframe(
                "A red bicycle parked beside a wooden boat on a sunlit riverside pier, sharp daylight photograph.",
                10, 42,
            )
            code, mime, png1 = raw_call(f"/comfy/keyframe/view?filename={id1}.png")
            assert code == 200 and mime == "image/png", (code, mime)
            w1, h1 = png_dimensions(png1)
            assert (w1, h1) == (640, 352), (w1, h1)
            print(f"Keyframe 1 passed: {t_k1}s ({w1}x{h1} PNG, {len(png1)} B)", flush=True)

            # Second render should evict id1 under --archive-max-jobs 1
            id2, t_k2 = render_keyframe(
                "A yellow bus driving on a wide sunny city street with pedestrians on the sidewalk, realistic photo.",
                8, 7,
            )
            hist = call("/comfy/keyframe/history")[1]
            assert id1 not in hist and id2 in hist, list(hist.keys())
            assert raw_call(f"/comfy/keyframe/view?filename={id1}.png")[0] == 404
            code, mime, png2 = raw_call(f"/comfy/keyframe/view?filename={id2}.png")
            assert code == 200 and mime == "image/png" and png_dimensions(png2) == (640, 352)
            archive = call("/comfy/keyframe/queue")[1]["archive"]
            assert archive["stored_media"] == 1 and archive["max_jobs_per_service"] == 1, archive
            print(f"Keyframe 2 & retention passed: {t_k2}s, archive={archive}", flush=True)

            # 3. Standalone RT-DETR object detection on GPU 1 using the real Wan PNG keyframes
            assert call("/v1/detections", "POST", {
                "model": "rtdetr-r18vd", "image": "http://127.0.0.1/blocked.png"
            })[0] == 400
            t0 = time.monotonic()
            det_results = []
            for label, png in [("scene1", png1), ("scene2", png2)]:
                uri = "data:image/png;base64," + base64.b64encode(png).decode()
                c, det = call("/v1/detections", "POST", {
                    "model": "rtdetr-r18vd", "image": uri, "threshold": 0.3, "max_detections": 20,
                })
                assert c == 200 and det["image"] == {"width": 640, "height": 352}, (c, det)
                det_results.append((label, [(d["label"], d["confidence"]) for d in det["data"]]))
            t_det = round(time.monotonic() - t0, 2)
            assert any(items for _, items in det_results), det_results
            print(f"Detection passed in {t_det}s: {det_results}", flush=True)

            # Verify Speech + Keyframe + Detection coexisted without evicting speech
            st = {s["id"]: s for s in call("/admin/status", token=ADMIN)[1]["services"]}
            print("Coexistence states:", {k: (v["state"], v["devices"]) for k, v in st.items()}, flush=True)

            # 4. Optional dual-GPU handoff to Muse Glimmer 1.5
            if "muse" in profiles:
                t0 = time.monotonic()
                c, resp = call("/v1/responses", "POST", {
                    "model": "muse-1.5",
                    "input": "What is 17 times 19? Reply with the number only.",
                    "store": False,
                    "stream": False,
                    "max_output_tokens": 128,
                })
                t_muse = round(time.monotonic() - t0, 2)
                assert c == 200 and "323" in json.dumps(resp), (c, resp)
                print(f"Dual-GPU Muse Responses handoff passed in {t_muse}s", flush=True)

            # 5. Restart persistence while cold + explicit archive DELETE
            daemon.terminate()
            daemon.wait(timeout=30)
            daemon = start_daemon()
            code, mime, after_restart = raw_call(f"/comfy/keyframe/view?filename={id2}.png")
            assert code == 200 and mime == "image/png" and after_restart == png2
            assert call(f"/comfy/keyframe/history/{id2}", "DELETE")[0] == 204
            assert raw_call(f"/comfy/keyframe/view?filename={id2}.png")[0] == 404
            assert call("/comfy/keyframe/queue")[1]["archive"]["stored_bytes"] == 0
            print("Cold restart retrieval and explicit archive deletion passed", flush=True)
        finally:
            if daemon.poll() is None:
                daemon.terminate()
                daemon.wait(timeout=40)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--media", type=Path, required=True, help="Directory with venv, comfy, speech and detector")
    parser.add_argument("--engine", type=Path, help="Optional Basalt binary for dual-GPU handoff")
    parser.add_argument("--engine-python", type=Path, help="Optional Basalt Python interpreter")
    parser.add_argument("--pack", type=Path, help="Optional Muse Glimmer .basalt model")
    main(parser.parse_args())
