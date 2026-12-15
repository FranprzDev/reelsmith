#!/usr/bin/env python3
"""Reproducible render benchmark for Reelsmith.

Builds a fixed set of inputs (flat clips, alpha overlays, 360 footage), renders four configs with the
`promo` binary you point it at, and prints the wall time and the per-stage time of every run. Everything
is generated from scratch and nothing is downloaded, so two binaries measured with the same arguments on
the same machine are directly comparable.

usage:
  scripts/bench/bench.py --binary target/release/promo [--reelsmith target/release/reelsmith]
                         [--runs 3] [--workdir /tmp/reelsmith-bench] [--json out.json] [--tier preview]

  --tier preview (360p, default) or draft (720p)
  --only flat,overlays      run only some configs
  --keep                    keep the workdir (inputs, outputs, logs)

The 360 config needs the `reelsmith` binary (it flattens an equirectangular clip first); without it that
config is skipped and the report says so.
"""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time

STAGES = ["plate", "audio", "render", "mux", "srt", "qa"]


def run(cmd, cwd=None, capture=True):
    return subprocess.run(cmd, cwd=cwd, check=True, text=True,
                          stdout=subprocess.PIPE if capture else None,
                          stderr=subprocess.PIPE if capture else None)


def have(binary):
    return binary is not None and os.path.isfile(binary) and os.access(binary, os.X_OK)


def ffmpeg(*args, cwd=None):
    run(["ffmpeg", "-y", "-v", "error", *args], cwd=cwd)


def make_media(workdir):
    """Deterministic inputs: three 6 s clips, two alpha overlays, one equirectangular clip."""
    clips = os.path.join(workdir, "clips")
    motion = os.path.join(workdir, "motion")
    os.makedirs(clips, exist_ok=True)
    os.makedirs(motion, exist_ok=True)
    marker = os.path.join(workdir, ".media-v1")
    if os.path.exists(marker):
        return clips, motion

    # three different kinds of footage: synthetic detail, a moving gradient, and a noisy scene
    ffmpeg("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=6",
           "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
           os.path.join(clips, "detail.mp4"))
    ffmpeg("-f", "lavfi", "-i", "gradients=s=1280x720:r=30:d=6:c0=0x2b1055:c1=0x7597de:c2=0xf72585:nb_colors=3:speed=0.03",
           "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
           os.path.join(clips, "gradient.mp4"))
    ffmpeg("-f", "lavfi", "-i", "color=c=0x101820:s=1280x720:r=30:d=6",
           "-f", "lavfi", "-i", "color=c=0xffd166:s=220x160:r=30:d=6",
           "-filter_complex", "[0:v][1:v]overlay=x='mod(t*180,1280)-110':y=280:shortest=1",
           "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
           os.path.join(clips, "sweep.mp4"))

    # two alpha motion graphics, the same shape the harness uses for overlays
    for name, size, color in (("title_card", "720x180", "0xffd166"), ("cta", "640x220", "0x3ee8b5")):
        ffmpeg("-f", "lavfi", "-i", f"color=c=black@0.0:s={size}:r=30:d=2,format=rgba,"
               f"drawbox=x=20:y=20:w=iw-40:h=ih-40:color={color}@1:t=fill:replace=1,"
               "fade=t=in:st=0:d=0.3:alpha=1",
               "-f", "lavfi", "-i", "sine=frequency=880:duration=0.35,afade=t=out:st=0.1:d=0.25",
               "-map", "0:v", "-map", "1:a", "-c:v", "qtrle", "-c:a", "pcm_s16le",
               os.path.join(motion, f"{name}.mov"))

    # an equirectangular clip for the 360 config: a marker sweeping across the world
    ffmpeg("-f", "lavfi", "-i", "color=c=0x101820:s=2048x1024:r=30:d=6",
           "-f", "lavfi", "-i", "color=c=0xffd166:s=160x260:r=30:d=6",
           "-filter_complex", "[0:v]drawbox=x=0:y=500:w=2048:h=16:color=0x2b4a6f@1:t=fill[bg];"
                              "[bg][1:v]overlay=x='mod(t*260,2048)-80':y=380:shortest=1",
           "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
           os.path.join(workdir, "equirect.mp4"))

    with open(marker, "w") as f:
        f.write("1\n")
    return clips, motion


CONFIGS = {
    "flat": """[video]
name = "bench_flat"
aspect = "9:16"

[paths]
clips = "clips"
motion = "motion"

[[beat]]
text = "THREE CLIPS | ONE CUT"
clip = "detail@0.0"
dur = 4.0

[[beat]]
text = "A SECOND BEAT"
clip = "gradient@0.0"
dur = 4.0

[[beat]]
text = "AND A THIRD"
clip = "sweep@0.0"
dur = 4.0

[music]
kind = "procedural"
bpm = 128
""",
    "overlays": """[video]
name = "bench_overlays"
aspect = "9:16"

[paths]
clips = "clips"
motion = "motion"

[[beat]]
text = "OVERLAY ONE"
clip = "detail@0.0"
dur = 4.0
overlay = "title_card"

[[beat]]
text = "OVERLAY TWO"
clip = "gradient@0.0"
dur = 4.0
overlay = "title_card"

[[beat]]
text = "OVERLAY THREE"
clip = "sweep@0.0"
dur = 4.0
overlay = "title_card"

[music]
kind = "procedural"
bpm = 128
""",
    "captions": """[video]
name = "bench_captions"
aspect = "9:16"

[paths]
clips = "clips"
motion = "motion"

[captions]
enabled = true

[[beat]]
text = "BURNED IN CAPTIONS | ALL THE WAY"
clip = "detail@0.0"
dur = 4.0

[[beat]]
text = "SECOND LINE OF TEXT"
clip = "gradient@0.0"
dur = 4.0

[[beat]]
text = "THIRD LINE OF TEXT"
clip = "sweep@0.0"
dur = 4.0

[music]
kind = "procedural"
bpm = 128
""",
    "three-sixty": """[video]
name = "bench_360"
aspect = "9:16"

[paths]
clips = "clips"
motion = "motion"

[[beat]]
text = "FROM A 360 CAMERA"
clip = "flat360@0.0"
dur = 4.0

[[beat]]
text = "FLATTENED FIRST"
clip = "detail@0.0"
dur = 4.0

[music]
kind = "procedural"
bpm = 128
""",
}


def write_configs(workdir):
    out = {}
    for name, body in CONFIGS.items():
        d = os.path.join(workdir, name)
        os.makedirs(d, exist_ok=True)
        for sub in ("clips", "motion"):
            src = os.path.join(workdir, sub)
            dst = os.path.join(d, sub)
            if not os.path.islink(dst):
                if os.path.exists(dst):
                    shutil.rmtree(dst)
                os.symlink(src, dst)
        path = os.path.join(d, "brief.toml")
        with open(path, "w") as f:
            f.write(body)
        out[name] = path
    return out


def flatten_360(reelsmith, workdir, tier):
    """Flattens the equirectangular clip into the clips folder, so the 360 config renders like any other."""
    out = os.path.join(workdir, "clips", "flat360.mp4")
    if os.path.exists(out):
        return 0.0
    started = time.perf_counter()
    req = {"input": os.path.join(workdir, "equirect.mp4"), "output": out, "width": 1280}
    call = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "mcp_call.py")
    run([sys.executable, call, reelsmith, "flatten_360", json.dumps(req)])
    return time.perf_counter() - started


def parse_events(stdout):
    """Stage events carry the elapsed time when the stage changes. Stages can overlap (audio runs while the
    frames render), so a stage's own time is its done minus its own start, never a difference between stages."""
    started = {}
    stages = {}
    timings = {}
    result = None
    for line in stdout.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            ev = json.loads(line)
        except json.JSONDecodeError:
            continue
        if ev.get("event") == "stage":
            stage, status, seconds = ev.get("stage"), ev.get("status"), ev.get("seconds")
            if status == "start":
                started[stage] = seconds
            elif status in ("done", "skipped", "failed"):
                begin = started.get(stage, 0.0)
                stages[stage] = round((seconds or 0.0) - (begin or 0.0), 2)
        elif ev.get("event") == "timing":
            timings[ev.get("name")] = ev.get("seconds")
        elif ev.get("event") == "result":
            result = ev
    return stages, timings, result


def render_once(binary, config, tier, workdir, jobs):
    build = os.path.join(os.path.dirname(config), "build")
    out_dir = os.path.join(os.path.dirname(config), "out")
    for d in (build, out_dir):
        shutil.rmtree(d, ignore_errors=True)
    cmd = [binary, "build", config, "--json", "--jobs", str(jobs)]
    if tier == "preview":
        cmd.append("--preview")
    started = time.perf_counter()
    proc = subprocess.run(cmd, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    wall = time.perf_counter() - started
    stages, timings, result = parse_events(proc.stdout)
    ok = proc.returncode == 0
    return {"wall": wall, "ok": ok, "code": proc.returncode, "stages": stages, "timings": timings,
            "result": result, "stderr_tail": proc.stderr[-600:] if not ok else ""}


def per_stage_durations(stages):
    return {stage: stages[stage] for stage in STAGES if stages.get(stage) is not None}


def machine_info(binary, reelsmith):
    def sh(cmd):
        try:
            return run(cmd).stdout.strip()
        except Exception:
            return "?"

    def digest(path):
        if not path or not os.path.isfile(path):
            return "?"
        h = hashlib.sha256()
        with open(path, "rb") as f:
            for chunk in iter(lambda: f.read(1 << 20), b""):
                h.update(chunk)
        return h.hexdigest()[:12]

    return {
        "cpu": sh(["bash", "-lc", "grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | sed 's/^ //'"]),
        "cores": os.cpu_count(),
        "ram_gb": round(os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES") / 1e9, 1),
        "kernel": platform.platform(),
        "ffmpeg": sh(["ffmpeg", "-version"]).splitlines()[0] if sh(["ffmpeg", "-version"]) else "?",
        "promo": digest(binary),
        "reelsmith": digest(reelsmith),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True, help="promo binary to measure")
    ap.add_argument("--reelsmith", default=None, help="reelsmith binary, for the 360 config")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--workdir", default="/tmp/reelsmith-bench")
    ap.add_argument("--json", default=None, help="write the full report as JSON here")
    ap.add_argument("--tier", choices=["preview", "draft"], default="preview")
    ap.add_argument("--only", default=None, help="comma-separated config names")
    ap.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--label", default=None, help="name of this binary in the report")
    a = ap.parse_args()

    if not have(a.binary):
        sys.exit(f"not an executable: {a.binary}")
    os.makedirs(a.workdir, exist_ok=True)
    clips, motion = make_media(a.workdir)
    configs = write_configs(a.workdir)
    wanted = [c.strip() for c in a.only.split(",")] if a.only else list(configs)

    flatten_seconds = None
    if "three-sixty" in wanted:
        if have(a.reelsmith):
            flatten_seconds = round(flatten_360(a.reelsmith, a.workdir, a.tier), 2)
        else:
            wanted.remove("three-sixty")

    label = a.label or os.path.basename(a.binary)
    info = machine_info(a.binary, a.reelsmith)
    report = {"label": label, "tier": a.tier, "runs": a.runs, "jobs": a.jobs,
              "machine": info, "flatten_360_s": flatten_seconds, "configs": {}}

    print(f"# bench: {label}  tier={a.tier}  runs={a.runs}  jobs={a.jobs}")
    print(f"# cpu={info['cpu']} cores={info['cores']} ram={info['ram_gb']}GB promo={info['promo']}")
    if flatten_seconds is not None:
        print(f"# flatten_360 (one clip): {flatten_seconds:.2f}s")
    header = f"{'config':<12} {'run':>3} {'total':>7} " + " ".join(f"{s:>7}" for s in STAGES) + f" {'status':>7}"
    print(header)

    for name in wanted:
        rows = []
        for i in range(a.runs):
            r = render_once(a.binary, configs[name], a.tier, a.workdir, a.jobs)
            stages = per_stage_durations(r["stages"])
            rows.append({"run": i + 1, "total": round(r["wall"], 2), "stages": stages,
                         "timings": r["timings"], "ok": r["ok"], "code": r["code"],
                         "stderr_tail": r["stderr_tail"]})
            cells = " ".join(f"{stages.get(s, 0):>7.2f}" if s in stages else f"{'-':>7}" for s in STAGES)
            print(f"{name:<12} {i + 1:>3} {r['wall']:>7.2f} {cells} {'ok' if r['ok'] else 'FAIL':>7}")
        ok_rows = [r for r in rows if r["ok"]]
        summary = {
            "total_median": round(statistics.median([r["total"] for r in ok_rows]), 2) if ok_rows else None,
            "stage_median": {s: round(statistics.median([r["stages"][s] for r in ok_rows if s in r["stages"]]), 2)
                             for s in STAGES
                             if any(s in r["stages"] for r in ok_rows)},
            "timing_median": {k: round(statistics.median([r["timings"][k] for r in ok_rows if k in r["timings"]]), 3)
                              for k in sorted({k for r in ok_rows for k in r["timings"]})},
            "runs": rows,
        }
        report["configs"][name] = summary
        if summary["total_median"] is not None:
            print(f"{name:<12} {'med':>3} {summary['total_median']:>7.2f} "
                  + " ".join(f"{summary['stage_median'].get(s, 0):>7.2f}" if s in summary["stage_median"] else f"{'-':>7}" for s in STAGES))

    steps = sorted({k for c in report["configs"].values() for k in c["timing_median"]})
    if steps:
        print()
        print("# steps inside the stages (median, seconds)")
        print(f"{'config':<12} " + " ".join(f"{k.replace('audio.', 'a.'):>10}" for k in steps))
        for name, c in report["configs"].items():
            if c["total_median"] is None:
                continue
            print(f"{name:<12} " + " ".join(f"{c['timing_median'].get(k, 0):>10.3f}" for k in steps))

    if a.json:
        with open(a.json, "w") as f:
            json.dump(report, f, indent=1)
        print(f"# report: {a.json}")
    if not a.keep:
        shutil.rmtree(os.path.join(a.workdir, "flat", "build"), ignore_errors=True)


if __name__ == "__main__":
    main()
