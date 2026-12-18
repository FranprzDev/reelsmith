# The whole method, end to end

`run.py` drives Reelsmith the way a host does: it speaks JSON-RPC to the `reelsmith` binary on stdin/stdout and walks
the flow the server itself describes: `make_sample_clips`, `list_clips`, `create_project`, `write_brief`,
`render` (360p preview), `get_qa`.

Nothing here is hand-made. The clips are drawn by FFmpeg from the built-in procedural library, the brief is authored in
the script the way an agent authors one, every step goes through a tool, and the render is checked before it is shown.
Re-run it and compare the numbers.

```bash
python3 examples/research-demo/run.py                 # uses `reelsmith` on PATH
python3 examples/research-demo/run.py --bin ~/.local/bin/reelsmith --work /tmp/demo
```

Needs Python 3.9+ and FFmpeg on PATH. On this repository's CI-sized machine (2 vCPU, no GPU) it takes about 40
seconds and produces a 9.6 s 360x640 preview: 289 frames, burned-in captions, procedural music, three flash cuts, an end card,
an SRT sidecar and a QA report with a contact sheet.

## What to look at

- **Step 2**: `list_clips` reports the role of every file, so the alpha motion graphics are told apart from footage
  before anything is authored.
- **Step 4**: `write_brief` returns the resolved plan (frames, shots, flashes, captions, the music bed) before a
  single frame is rendered. A typo in a clip name comes back as a missing file with the closest existing names.
- **Step 5**: `render` returns the MP4, the SRT and the encoder it chose, with the reason each hardware encoder did not
  open on this machine.
- **Step 6**: `get_qa` is the check every render is held to: duration, size, integrated loudness, true peak, black
  frames, per-shot motion, caption size. The preview here lands at −14.03 LUFS with a −1.69 dBTP true peak.

## What only this does

A 720p draft or a 1080p final **refuses to run until a preview of the same config and the same input files exists**
(`<config>.preview.json` is the proof), so a cut cannot reach a reviewer without having been seen small first; and
every render carries its own QA numbers instead of a promise. The measurement method behind the performance work is in
[`scripts/bench/`](../../scripts/bench/) and its results in [`docs/PERFORMANCE_0.5.0.md`](../../docs/PERFORMANCE_0.5.0.md).
