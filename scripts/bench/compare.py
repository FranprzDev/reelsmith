#!/usr/bin/env python3
"""Compares two reports written by bench.py: the 'before' and 'after' binaries.

usage: scripts/bench/compare.py before.json after.json

Prints one row per config (total wall time) and one row per stage, with the delta and the percentage. Only
configs and stages present in both reports are compared; a config that failed on either side is listed as
failed instead of being averaged.
"""
import json
import sys

STAGES = ["plate", "audio", "render", "mux", "srt", "qa"]


def load(path):
    with open(path) as f:
        return json.load(f)


def pct(before, after):
    if not before:
        return "?"
    return f"{(after - before) / before * 100:+.1f}%"


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    before, after = load(sys.argv[1]), load(sys.argv[2])
    print(f"# before: {before['label']} ({before['machine']['promo']})  tier={before['tier']}")
    print(f"# after:  {after['label']} ({after['machine']['promo']})  tier={after['tier']}")
    if before["machine"]["cpu"] != after["machine"]["cpu"] or before["machine"]["cores"] != after["machine"]["cores"]:
        print("# WARNING: the two runs were not on the same machine, the numbers are not comparable")

    print()
    print(f"{'config':<14} {'before':>8} {'after':>8} {'delta':>8} {'%':>8}")
    totals_before = totals_after = 0.0
    compared = 0
    for name, b in before["configs"].items():
        a = after["configs"].get(name)
        if not a:
            continue
        if b["total_median"] is None or a["total_median"] is None:
            print(f"{name:<14} {'FAILED':>8} {'FAILED':>8}")
            continue
        totals_before += b["total_median"]
        totals_after += a["total_median"]
        compared += 1
        print(f"{name:<14} {b['total_median']:>8.2f} {a['total_median']:>8.2f} "
              f"{a['total_median'] - b['total_median']:>+8.2f} {pct(b['total_median'], a['total_median']):>8}")
    if compared:
        print(f"{'TOTAL':<14} {totals_before:>8.2f} {totals_after:>8.2f} "
              f"{totals_after - totals_before:>+8.2f} {pct(totals_before, totals_after):>8}")

    print()
    print(f"{'stage':<14} " + " ".join(f"{s:>9}" for s in STAGES))
    for name, b in before["configs"].items():
        a = after["configs"].get(name)
        if not a or b["total_median"] is None or a["total_median"] is None:
            continue
        cells = []
        for s in STAGES:
            bv, av = b["stage_median"].get(s), a["stage_median"].get(s)
            cells.append(f"{av - bv:>+9.2f}" if bv is not None and av is not None else f"{'-':>9}")
        print(f"{name:<14} " + " ".join(cells))
    steps = sorted({k for c in before["configs"].values() for k in c.get("timing_median", {})}
                   | {k for c in after["configs"].values() for k in c.get("timing_median", {})})
    if steps:
        print()
        print("# steps inside the stages, delta in seconds (negative is faster)")
        print(f"{'config':<14} " + " ".join(f"{k.replace('audio.', 'a.'):>10}" for k in steps))
        for name, b in before["configs"].items():
            a = after["configs"].get(name)
            if not a:
                continue
            cells = []
            for k in steps:
                bv = b.get("timing_median", {}).get(k)
                av = a.get("timing_median", {}).get(k)
                cells.append(f"{av - bv:>+10.3f}" if bv is not None and av is not None else f"{'-':>10}")
            print(f"{name:<14} " + " ".join(cells))

    if before.get("flatten_360_s") is not None and after.get("flatten_360_s") is not None:
        print(f"{'flatten_360':<14} {before['flatten_360_s']:>8.2f} {after['flatten_360_s']:>8.2f} "
              f"{after['flatten_360_s'] - before['flatten_360_s']:>+8.2f} "
              f"{pct(before['flatten_360_s'], after['flatten_360_s']):>8}")


if __name__ == "__main__":
    main()
