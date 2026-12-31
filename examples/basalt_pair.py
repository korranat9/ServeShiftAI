"""Write local launch permissions and a catalog for two NVIDIA cards.

This script never downloads or launches anything. Inspect the generated files
before starting the daemon. The optional idle workers are disabled by default.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess


def devices():
    rows = subprocess.check_output(
        ["/usr/bin/nvidia-smi", "--query-gpu=uuid", "--format=csv,noheader"], text=True
    ).splitlines()
    if len(rows) != 2 or len(set(rows)) != 2 or not all(x.startswith("GPU-") for x in rows):
        raise RuntimeError("This example expects exactly two NVIDIA GPUs")
    return rows


def multimedia(root, ids, home, profiles, services, shared):
    root = root.absolute()
    shared = dict(shared, queue_ms=900000)
    services[0].update(protocol="chat_responses", queue_ms=900000, idle_ms=30000)
    for key, title, protocol, port, args, card, cpu, ram, vram, model, aliases in [
        ("wan", "ComfyUI · Wan 2.2 5B", "comfy", 18588,
         [str(root / "comfy/main.py"), "--listen", "127.0.0.1", "--port", "18588",
          "--offline", "--disable-auto-launch", "--disable-all-custom-nodes",
          "--whitelist-custom-nodes", "serveshift_tts", "--preview-method", "none",
          "--disable-metadata", "--reserve-vram", "1.8", "--disable-dynamic-vram"],
         0, 8, 24576, 13824, "", []),
        ("e5", "Multilingual E5 Small", "embeddings", 18589,
         [str(root / "embeddings.py"), "--port", "18589", "--weights", str(root / "e5")],
         1, 2, 4096, 2048, "multilingual-e5-small", ["e5-small"]),
        ("speech", "MakHamTTS · Thai speech", "speech", 18590,
         [str(root / "speech.py"), "--port", "18590", "--weights", str(root / "speech")],
         None, 2, 1024, 0, "makham-tts", ["makham-tts"]),
        ("detect", "RT-DETR r18vd · Detection", "detection", 18591,
         [str(root / "detect.py"), "--port", "18591", "--weights", str(root / "detector")],
         1, 2, 4096, 2048, "rtdetr-r18vd", ["rtdetr-r18vd"]),
    ]:
        profiles[key] = dict(executable=str(root / "venv/bin/python"), args=args,
                             work_dir=str(home), port=port)
        resources = (
            dict(cpu_threads=cpu, ram_mib=ram, gpu_count=0, vram_mib=0, gpu_ids=[], exclusive=False)
            if card is None
            else dict(cpu_threads=cpu, ram_mib=ram, gpu_count=1,
                      vram_mib=vram, gpu_ids=[ids[card]], exclusive=True)
        )
        spec = dict(shared, id=key, name=title, protocol=protocol, enabled=True,
                    port=port, priority=2, idle_ms=45000 if card == 0 else 90000,
                    model=model, aliases=aliases, resources=resources)
        if key == "wan":
            spec["readiness"] = "/api/system_stats"
        services.append(spec)


def build(args):
    ids = devices()
    out = args.out.absolute()
    out.mkdir(mode=0o700, parents=True, exist_ok=False)
    home = out / "work"
    home.mkdir(mode=0o700)
    port = args.port
    command = [
        "serve", "--python", str(args.python.absolute()), "--model", str(args.pack.absolute()),
        "--alias", "muse-1.5", "--host", "127.0.0.1", "--port", str(port),
        "--gpu", "0,1", "--gpu-mode", "split", "--gpu-share", "1,1",
        "--kv", "fp16", "--max-context", "131072", "--spec", "16",
        "--vision", "dynamic", "--vram-reserve-mib", "1536",
        "--health-loading", "503", "--reasoning-effort", "none",
    ]
    profiles = {"muse": dict(executable=str(args.engine.absolute()), args=command,
                             work_dir=str(home), port=port)}
    shared = dict(backend="process", readiness="/health", slots=1, concurrency=1,
                  queue_ms=180000, startup_ms=150000, stop_ms=20000)
    services = [
        dict(**shared, id="muse", name="Muse Glimmer 1.5 · 30B", enabled=True,
             port=port, priority=3, idle_ms=90000, aliases=["muse-1.5"], model="muse-1.5",
             resources=dict(cpu_threads=6, ram_mib=16384, gpu_count=2, vram_mib=12288,
                            gpu_ids=ids, exclusive=True))
    ]
    if args.media:
        multimedia(args.media, ids, home, profiles, services, shared)
    if args.worker:
        for index, device in enumerate(ids):
            key = f"grid-{index}"
            profiles[key] = dict(executable=str(args.worker.absolute()), args=[],
                                 work_dir=str(home), port=0)
            services.append(dict(
                **shared, id=key, name=f"Grid smoothing · GPU {index}", enabled=False,
                model="", aliases=[], port=0, priority=0, idle_ms=0,
                idle=dict(delay_ms=15000, preemptible=True, restart_ms=0, whole_host=False),
                resources=dict(cpu_threads=1, ram_mib=512, gpu_count=1, vram_mib=1536,
                               gpu_ids=[device], exclusive=True)))
    catalog = dict(revision=0, services=services, budget=dict(
        live=True, cpu_threads=8, ram_mib=24576, gpus={device: 13312 for device in ids}))
    if args.media:
        catalog["budget"].update(cpu_threads=12, ram_mib=32768,
                                 gpus={device: 14336 for device in ids})
    for name, data in [("profiles", profiles), ("catalog", catalog)]:
        (out / f"{name}.json").write_text(json.dumps(data, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ["engine", "python", "pack", "out"]:
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--media", type=Path, help="Prepared media directory from docs/video.md")
    parser.add_argument("--worker", type=Path, help="Optional compiled idle_cuda.cu example")
    parser.add_argument("--port", type=int, default=18581)
    os.umask(0o077)
    build(parser.parse_args())
