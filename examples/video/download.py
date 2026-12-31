"""Explicit download for the optional Wan, E5 and narration examples (Python 3.11+)."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Private directory containing comfy/")
    args = parser.parse_args()
    manifest = json.loads(Path(__file__).with_name("models.json").read_text())
    for relative, digest, repo, revision, name in manifest:
        path = args.directory / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        partial = path.with_name(path.name + ".part")
        source = path if path.exists() else partial
        if source == partial:
            url = f"https://huggingface.co/{repo}/resolve/{revision}/{name}"
            subprocess.run(["curl", "--fail", "--location", "--retry", "4",
                            "--proto", "=https", "-C", "-", "-o", str(partial), url], check=True)
        with source.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != digest:
                raise ValueError(f"SHA-256 mismatch for {source}")
        if source == partial:
            partial.rename(path)
        print("Verified", relative, flush=True)


if __name__ == "__main__":
    main()
