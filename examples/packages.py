"""Generate operator-reviewed, pinned CUDA service packages without launching engines."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SIZES = {
    "detector/config.json": 5267,
    "detector/preprocessor_config.json": 841,
    "detector/model.safetensors": 80904152,
    "e5/config.json": 655,
    "e5/model.safetensors": 470641600,
    "e5/special_tokens_map.json": 167,
    "e5/tokenizer.json": 17082730,
    "e5/tokenizer_config.json": 443,
}


def generate(args):
    out = args.output.absolute()
    out.mkdir(mode=0o700, parents=True, exist_ok=False)
    profiles = json.loads(args.profiles.read_text()) if args.profiles else {}
    packages = []
    for folder, title, adapter, protocol, port, model in [
        ("detector", "Object detection · RT-DETR", "detect", "detection", 18691, "rtdetr-r18vd"),
        ("e5", "Text vectors · E5 Small", "embeddings", "embeddings", 18692, "multilingual-e5-small"),
    ]:
        key = "library-" + folder
        if key in profiles:
            raise ValueError("Profile already exists")
        work = out / key
        work.mkdir(mode=0o700)
        profiles[key] = dict(executable=str(args.python.absolute()), port=port,
                             work_dir=str(work), args=[str(ROOT / (adapter + ".py")),
                             "--port", str(port), "--weights", str(out / folder)])
        service = dict(id=key, name=title, enabled=True, backend="process", protocol=protocol,
                       aliases=[key], model=model, port=port, readiness="/health", slots=1,
                       priority=2, concurrency=1, queue_ms=900000, startup_ms=150000,
                       idle_ms=18000, stop_ms=20000, resources=dict(cpu_threads=2,
                       ram_mib=4096, gpu_count=1, vram_mib=2048, gpu_ids=[], exclusive=True))
        files = []
        for path, digest, repo, rev, filename in json.loads((ROOT / "video/models.json").read_text()):
            if path.startswith(folder + "/"):
                source = (str(args.cache.absolute() / path) if args.cache else
                          f"https://huggingface.co/{repo}/resolve/{rev}/{filename}")
                files.append(dict(source=source, target=str(out / path), sha256=digest,
                                  bytes=SIZES[path]))
        packages.append(dict(service=service, files=files))
    for filename, data in [("profiles.json", profiles), ("packages.json", packages)]:
        with (out / filename).open("x") as stream:
            json.dump(data, stream, indent=2)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New private directory")
    parser.add_argument("--python", required=True, type=Path, help="Prepared Python interpreter")
    parser.add_argument("--profiles", type=Path, help="Merge an existing trusted profile file")
    parser.add_argument("--cache", type=Path, help="Offline source containing detector/ and e5/")
    generate(parser.parse_args())
