#!/usr/bin/env python3
"""Run Reelsmith's whole method end to end, the way a host does it: over MCP.

It speaks JSON-RPC to the `reelsmith` binary on stdin/stdout, exactly like Claude Desktop, Codex or any other MCP
client, and walks the flow the server describes when it starts:

    make_sample_clips -> list_clips -> create_project -> write_brief -> render (preview) -> get_qa

Nothing is hand-made: the clips are drawn by FFmpeg from the built-in procedural library, the brief is authored here
the way an agent would author it, and every step goes through a tool. At the end it prints the files and the QA
numbers, so the whole thing can be re-run and compared.

    python3 examples/research-demo/run.py [--bin PATH] [--work DIR] [--keep]

The binary comes from --bin, then $REELSMITH_BIN, then `reelsmith` on PATH. It needs FFmpeg on PATH, like any render.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path


class Mcp:
    """The smallest MCP client that can drive a local stdio server."""

    def __init__(self, binary: str):
        self.proc = subprocess.Popen(
            [binary],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self.next_id = 0
        self.instructions = ""
        self._call("initialize", {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": {"name": "reelsmith-research-demo", "version": "1"},
        })
        self._notify("notifications/initialized", {})

    def _send(self, payload: dict) -> None:
        self.proc.stdin.write(json.dumps(payload) + "\n")
        self.proc.stdin.flush()

    def _notify(self, method: str, params: dict) -> None:
        self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def _read_result(self, want_id: int) -> dict:
        while True:
            line = self.proc.stdout.readline()
            if not line:
                err = self.proc.stderr.read() if self.proc.poll() is not None else ""
                raise RuntimeError(f"the server closed the stream\n{err}")
            message = json.loads(line)
            if message.get("id") != want_id:
                continue  # progress notifications and log lines
            if "error" in message:
                raise RuntimeError(message["error"].get("message", message["error"]))
            return message["result"]

    def _call(self, method: str, params: dict) -> dict:
        self.next_id += 1
        self._send({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
        return self._read_result(self.next_id)

    def tool(self, tool_name: str, /, **arguments) -> dict:
        result = self._call("tools/call", {"name": tool_name, "arguments": arguments})
        text = "".join(part.get("text", "") for part in result.get("content", []))
        if result.get("isError"):
            raise RuntimeError(f"{tool_name} failed: {text}")
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            return {"text": text}

    def close(self) -> None:
        self.proc.stdin.close()
        self.proc.wait(timeout=30)


def step(number: int, title: str) -> None:
    print(f"\n[{number}] {title}")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default=os.environ.get("REELSMITH_BIN", "reelsmith"))
    parser.add_argument("--work", default=str(Path(__file__).resolve().parent / "work"))
    parser.add_argument("--keep", action="store_true", help="keep the work folder from an earlier run")
    args = parser.parse_args()

    binary = shutil.which(args.bin) or args.bin
    if not Path(binary).exists() and not shutil.which(binary):
        print(f"reelsmith binary not found: {args.bin} (pass --bin or set REELSMITH_BIN)", file=sys.stderr)
        return 2

    work = Path(args.work).resolve()
    if work.exists() and not args.keep:
        shutil.rmtree(work)
    clips = work / "clips"
    project = work / "project"
    work.mkdir(parents=True, exist_ok=True)

    started = time.time()
    mcp = Mcp(binary)
    try:
        step(1, "make_sample_clips: a procedural clip library, drawn by FFmpeg")
        made = mcp.tool("make_sample_clips", folder=str(clips))
        print("   ", json.dumps(made)[:300])

        step(2, "list_clips: what the folder holds, with the role of each file")
        listed = mcp.tool("list_clips", folder=str(clips))
        for clip in listed.get("clips", [])[:8]:
            print(f"    {clip.get('name'):<24} {clip.get('role', 'clip'):<7} {clip.get('duration_s', 0):.2f}s "
                  f"{clip.get('width')}x{clip.get('height')}")
        names = [clip["name"] for clip in listed.get("clips", []) if clip.get("role") == "clip"]
        if len(names) < 3:
            raise RuntimeError(f"the sample library produced {len(names)} clips, expected at least 3")

        step(3, "create_project: the style every beat inherits")
        mcp.tool(
            "create_project",
            project_dir=str(project),
            clips_folder=str(clips),
            motion_folder=str(clips),
            aspect="9:16",
            music="procedural",
            captions_burned_in=True,
        )
        print("    promo.toml written to", project)

        step(4, "write_brief: one beat per idea, then the resolved timeline")
        brief = mcp.tool(
            "write_brief",
            project_dir=str(project),
            name="research_demo",
            beats=[
                {"text": "ONE FOLDER | OF CLIPS", "clips": [{"name": names[0]}], "flash": True},
                {"text": "A BRIEF | WRITTEN | BY THE AGENT", "clips": [{"name": names[1]}], "flash": True},
                {"text": "A RENDER | THAT CHECKS | ITSELF", "clips": [{"name": names[2]}], "flash": True},
            ],
            end_card={"clip": {"name": names[0]}, "text": "reelsmith"},
        )
        timeline = brief.get("timeline") or brief
        print("    resolved:", json.dumps(timeline)[:400])
        config = brief.get("config") or str(project / "promo.toml")

        step(5, "render: the 360p preview")
        rendered = mcp.tool("render", config=config, resolution="preview", wait_seconds=600)
        while rendered.get("job_id") and rendered.get("state") in ("running", "queued"):
            rendered = mcp.tool("get_status", job_id=rendered["job_id"], wait_seconds=600)
        result = rendered.get("result") or {}
        print("    state:", rendered.get("state"), "in", rendered.get("elapsed_s"), "s")
        print("    video:", result.get("output"))
        print("    srt:  ", result.get("srt"))
        backend = result.get("backend") or {}
        print("    encoder:", backend.get("encoder"), "-", backend.get("reason", ""))

        step(6, "get_qa: the numbers every render is held to")
        qa = mcp.tool("get_qa", config=config, resolution="preview")
        print(f"    {'ok' if qa.get('ok') else 'FAILED'}: {qa.get('duration_s', 0):.2f}s, "
              f"{qa.get('width')}x{qa.get('height')}, {qa.get('integrated_lufs', 0):.2f} LUFS, "
              f"true peak {qa.get('true_peak_dbtp', 0):.2f} dBTP")
        print("    black frames:", len(qa.get("black_frames") or []), "| failures:", qa.get("failures") or "none")
        print("    report:", qa.get("report"))
        print("    contact sheet:", qa.get("contact_sheet"))
    finally:
        mcp.close()

    elapsed = time.time() - started
    print(f"\nDone in {elapsed:.1f}s. Files under {work}")
    for path in sorted(work.rglob("*.mp4")) + sorted(work.rglob("*.srt")):
        print(f"  {path.relative_to(work)}  {path.stat().st_size / 1e6:.2f} MB")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
