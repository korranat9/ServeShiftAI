"""Review public Hugging Face metadata and prepare local, verified package assets."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import quote, urlencode
from urllib.request import urlopen

HUB = "https://huggingface.co"


def metadata(path, **query):
    with urlopen(HUB + "/api/models" + path + "?" + urlencode(query), timeout=20) as response:
        return json.loads(response.read(8 * 1024 * 1024))


def inspect(repo, revision):
    if not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]*(/[A-Za-z0-9_][A-Za-z0-9_.-]*)?", repo):
        raise ValueError("Invalid repository")
    if revision and not re.fullmatch("[0-9a-f]{40}", revision):
        raise ValueError("Expected a full commit identifier")
    path = "/" + repo + ("/revision/" + revision if revision else "")
    model = metadata(path, blobs="true")
    commit = model["sha"]
    if not re.fullmatch("[0-9a-f]{40}", commit) or (revision and revision != commit):
        raise ValueError("Unexpected revision")
    return dict(repository=repo, revision=commit, license=(model.get("cardData") or {}).get("license"),
                files=[dict(name=f["rfilename"], bytes=f.get("size"),
                            sha256=(f.get("lfs") or {}).get("sha256")) for f in model["siblings"]])


def asset(info, filename, target):
    if not target.is_absolute() or ".." in target.parts:
        raise ValueError("Use an absolute destination")
    if not filename.endswith((".safetensors", ".gguf")) or any(
            part in ("", ".", "..") for part in filename.split("/")):
        raise ValueError("Choose a safetensors or GGUF weight file")
    entry = next((f for f in info["files"] if f["name"] == filename), None)
    if not entry or not re.fullmatch("[a-f0-9]{64}", entry["sha256"] or "") or not entry["bytes"]:
        raise ValueError("Missing size or published SHA-256")
    url = f"{HUB}/{info['repository']}/resolve/{info['revision']}/{quote(filename)}"
    return dict(source=url, target=str(target), bytes=entry["bytes"], sha256=entry["sha256"])


def verify(path, entry):
    if path.is_symlink() or not path.is_file() or path.stat().st_size != entry["bytes"]:
        raise ValueError("Unexpected size or file type")
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    if digest.hexdigest() != entry["sha256"]:
        raise ValueError("Checksum mismatch. Inspect and quarantine the partial file before retrying.")


def fetch(entry):
    target = Path(entry["target"])
    if target.exists() or target.is_symlink():
        verify(target, entry)
        return
    target.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    part = target.with_name("." + target.name + "." + entry["sha256"] + ".part")
    if part.is_symlink() or (part.exists() and not part.is_file()):
        raise ValueError("Unsafe partial file")
    if not part.exists() or part.stat().st_size < entry["bytes"]:
        subprocess.run(["/usr/bin/curl", "-q", "--fail", "--location", "--globoff",
                        "--proto", "=https", "--proto-redir", "=https", "--progress-bar",
                        "--connect-timeout", "20", "--max-time", "7200", "--max-filesize",
                        str(entry["bytes"]), "--continue-at", "-", "--output", str(part),
                        entry["source"]], check=True)
    verify(part, entry)
    os.link(part, target)
    part.unlink()


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(required=True, dest="action")
    actions.add_parser("search").add_argument("query")
    actions.add_parser("inspect").add_argument("repo")
    pin = actions.add_parser("pin")
    pin.add_argument("repo")
    pin.add_argument("revision")
    pin.add_argument("filename")
    pin.add_argument("target", type=Path)
    pin.add_argument("--fetch", action="store_true", help="Resume into a private operator-owned directory")
    args = parser.parse_args()
    if args.action == "search":
        result = [item["id"] for item in metadata("", search=args.query, limit=20)]
    elif args.action == "inspect":
        result = inspect(args.repo, None)
    else:
        result = asset(inspect(args.repo, args.revision), args.filename, args.target)
        if args.fetch:
            fetch(result)
            print("Verified the local asset.", file=sys.stderr)
    print(json.dumps(result, indent=2))
