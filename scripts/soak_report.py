"""Summarize a live or finished tests/soak.py sample stream."""
import argparse
import json
import math
from statistics import median
import sys


def report(lines):
    elapsed, count, gap = 0, 0, 0
    memory = []
    duration = None
    for line in lines:
        row = json.loads(line)
        if duration is not None or not isinstance(row, dict):
            raise ValueError("Unexpected sample after completion or invalid record")
        seconds = row.get("seconds")
        if type(seconds) not in (int, float) or not math.isfinite(seconds) or seconds < 0:
            raise ValueError("Invalid sample time")
        if row.get("completed") is True:
            # The final request may finish just beyond the requested duration.
            if row.get("cycles") != count or seconds <= 0:
                raise ValueError("Invalid completion marker")
            duration = seconds
            continue
        if row.get("cycle") != count + 1 or seconds < elapsed:
            raise ValueError("Missing or out-of-order sample")
        gap = max(gap, seconds - elapsed)
        count += 1
        elapsed = seconds
        rss = row["rss_kib"]
        if rss is not None:
            if type(rss) is not int or rss < 0:
                raise ValueError("Invalid resident memory")
            memory.append(rss)
    if not count:
        raise ValueError("No samples")
    summary = dict(completed=duration is not None, requested_seconds=duration,
                   cycles=count, last_sample_seconds=elapsed,
                   max_gap_seconds=round(gap, 3), rss_samples=len(memory))
    if memory:
        window = max(1, len(memory) // 10)
        summary["rss_kib"] = dict(minimum=min(memory), peak=max(memory), last=memory[-1],
                                  window_samples=window, first_median=median(memory[:window]),
                                  last_median=median(memory[-window:]))
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("samples", type=argparse.FileType("r"), help="JSONL file or - for stdin")
    parser.add_argument("--require-seconds", type=int, default=0)
    args = parser.parse_args()
    try:
        result = report(args.samples)
    except (ValueError, KeyError) as exc:
        parser.error(str(exc))
    print(json.dumps(result, indent=2))
    if args.require_seconds and (result["requested_seconds"] or 0) < args.require_seconds:
        sys.exit("Required run has not completed")
