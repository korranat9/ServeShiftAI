"""Audit resolved Cargo.lock dependencies for permissive licenses and safety lints."""
import collections
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
ALLOWED = {
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Unicode-3.0",
    "Zlib",
    "BSL-1.0",
    "Unlicense",
    "CC0-1.0",
}


def tokenize(expr):
    expr = expr.replace("/", " OR ")
    tokens = re.findall(r"\(|\)|AND|OR|[A-Za-z0-9._-]+(?:\s+WITH\s+[A-Za-z0-9._-]+)?", expr)
    return tokens


def eval_spdx(expr):
    """Return True if the SPDX expression can be satisfied exclusively with ALLOWED licenses."""
    if not expr or not expr.strip():
        return False
    tokens = tokenize(expr)
    pos = 0

    def parse_or():
        nonlocal pos
        left = parse_and()
        while pos < len(tokens) and tokens[pos] == "OR":
            pos += 1
            right = parse_and()
            left = left or right
        return left

    def parse_and():
        nonlocal pos
        left = parse_atom()
        while pos < len(tokens) and tokens[pos] == "AND":
            pos += 1
            right = parse_atom()
            left = left and right
        return left

    def parse_atom():
        nonlocal pos
        if pos >= len(tokens):
            raise ValueError(f"Unexpected end of SPDX expression: {expr}")
        tok = tokens[pos]
        if tok == "(":
            pos += 1
            val = parse_or()
            if pos >= len(tokens) or tokens[pos] != ")":
                raise ValueError(f"Unclosed parenthesis in SPDX expression: {expr}")
            pos += 1
            return val
        pos += 1
        return tok.strip() in ALLOWED

    result = parse_or()
    if pos != len(tokens):
        raise ValueError(f"Unexpected token {tokens[pos]!r} in SPDX expression: {expr}")
    return result


def check_unsafe_forbid():
    root_toml = (ROOT / "Cargo.toml").read_text()
    if 'unsafe_code = "forbid"' not in root_toml:
        raise SystemExit("Root Cargo.toml must forbid unsafe_code")
    for crate in ("crates/registry/Cargo.toml", "crates/runtime/Cargo.toml", "crates/daemon/Cargo.toml"):
        text = (ROOT / crate).read_text()
        if "workspace = true" not in text or "[lints]" not in text:
            raise SystemExit(f"{crate} must inherit workspace lints")


def main():
    check_unsafe_forbid()
    raw = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=ROOT,
        text=True,
    )
    meta = json.loads(raw)
    workspace = set(meta["workspace_members"])
    pkgs = {p["id"]: p for p in meta["packages"]}
    resolved = {n["id"] for n in meta["resolve"]["nodes"]}
    external = [pkgs[i] for i in sorted(resolved) if i not in workspace]

    failures = []
    counts = collections.Counter()
    for pkg in external:
        expr = pkg.get("license") or ""
        counts[expr or "MISSING"] += 1
        try:
            ok = eval_spdx(expr)
        except ValueError as err:
            failures.append((pkg["name"], pkg["version"], str(err)))
            continue
        if not ok:
            failures.append((pkg["name"], pkg["version"], expr or "MISSING"))

    print(f"Audited {len(external)} external crates from Cargo.lock (unsafe_code = forbid verified).")
    for expr, count in counts.most_common():
        print(f"  {count:3d}  {expr}")
    if failures:
        print("Disallowed or missing licenses:", file=sys.stderr)
        for name, ver, expr in failures:
            print(f"  - {name} {ver}: {expr}", file=sys.stderr)
        raise SystemExit(1)
    print("OK: all resolved dependencies satisfy permissive license policy.")


if __name__ == "__main__":
    main()
