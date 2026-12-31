"""Loopback timing experiment using only synthetic inputs and our own child."""
import http.client
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import time

from gateway import Gateway, wait


def milliseconds(call):
    start = time.perf_counter_ns()
    code, _ = call()
    if code != 200:
        raise RuntimeError(f"Unexpected HTTP status {code}")
    return (time.perf_counter_ns() - start) / 1e6


def report(samples):
    return {"median_ms": round(statistics.median(samples), 3),
            "p95_ms": round(sorted(samples)[math.ceil(len(samples) * 0.95) - 1], 3)}


def ticks(pid):
    stat = Path(f"/proc/{pid}/stat")
    if stat.is_file():
        fields = stat.read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    return None


def main():
    env = Gateway()
    try:
        env.setUp()
        env.spec.update(idle_ms=30000)
        if env.save() != 200:
            raise RuntimeError("Could not register fixture")
        pid = env.daemon.pid
        start = time.monotonic()
        cpu = ticks(pid)
        time.sleep(3)
        idle = None if cpu is None else round(100 * (ticks(pid) - cpu) / (time.monotonic() - start), 3)
        rss = int(subprocess.check_output(["ps", "-p", str(pid), "-o", "rss="]))

        def direct():
            client = http.client.HTTPConnection("127.0.0.1", env.upstream, timeout=3)
            try:
                client.request("POST", "/v1/chat/completions",
                               json.dumps(dict(env.request, model=env.spec["model"])),
                               {"Content-Type": "application/json"})
                reply = client.getresponse()
                return reply.status, json.loads(reply.read())
            finally:
                client.close()

        cold = milliseconds(env.chat)
        baseline, proxied = [], []
        for _ in range(50):
            baseline.append(milliseconds(direct))
            proxied.append(milliseconds(env.chat))
        wait(lambda: env.status()["services"][0]["active"] == 0)
        service = env.status()["services"][0]
        if service["starts"] != 1:
            raise RuntimeError("Expected one launch for all calls")
        print(json.dumps({
            "sample_pairs": len(baseline),
            "cold_ms": round(cold, 3),
            "idle_rss_kib": rss,
            "idle_one_core_percent": idle,
            "fixture": report(baseline),
            "gateway": report(proxied),
            "difference_of_medians_ms": round(statistics.median(proxied) - statistics.median(baseline), 3)
        }, indent=2))
    finally:
        env.doCleanups()


if __name__ == "__main__":
    main()
