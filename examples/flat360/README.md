# 360 footage

`flatten_360` takes an equirectangular clip (2:1, the frame any 360 camera writes: Insta360, GoPro Max, a phone
in panorama-video mode) and gives back a normal 16:9 clip where a moving subject stays in shot, so the rest of the
flow treats it like any other beat clip.

```
360 clip (2:1)  ->  flatten_360  ->  flat 16:9 .mp4 + preview PNG + camera path JSON
```

## Run it

```sh
cargo build --release -p reelsmith
examples/flat360/make_and_flatten.sh          # synthetic clip, no camera needed
```

The script writes `out/equirect.mp4` (the marker sweeping across the 360 frame), `out/flat.mp4` (the same moment
with the marker centred), the first frame of each as PNG, and `out/flat.framing.json` with the camera path.

On real footage:

```sh
python3 scripts/mcp_call.py target/release/reelsmith flatten_360 '{
  "input": "/abs/path/360.mp4",
  "output": "/abs/path/project/clips/city-walk.mp4",
  "width": 1920
}'
```

## What it does

- **Subject**: a running average of the frame is the background; what differs from it is the subject. Its centre is
  weighted over the frame on the unit sphere, so a subject at the seam of the equirect frame (±180°) is one subject.
- **Camera**: the look direction is smoothed on the unit sphere and the pan is capped in degrees per second, so the
  frame glides instead of snapping, and crossing the seam never takes the long way round.
- **Projection**: rectilinear sampling from the equirect frame, bilinear, with the horizontal field of view set by
  `fov_deg` (90° looks like a normal lens; 40° is a long lens on the subject, 140° keeps a room in shot).
- **Audio**: the source audio is kept.

## When it refuses

A clip with nothing moving against its background has no subject, and the call fails with the measurement
(`peak`/`ratio`) instead of picking an angle: a fixed framing is exactly what this tool exists to avoid. The same
happens when the subject is found in less than half the frames — the framing would be a guess for most of the clip.

## Knobs

| argument | default | what it changes |
|---|---|---|
| `fov_deg` | 90 | how wide the flat frame is; smaller = closer on the subject |
| `smoothing` | 0.8 | 0 follows frame by frame, 0.95 is very steady and lags more |
| `max_pan_deg_s` | 120 | how fast the camera may pan; lower cuts whipping |
| `width` | 1920 | output width, height is 16:9 |
| `duration_s` | whole clip | flatten only the first N seconds |

The output goes in the project's clips folder and is used by its `asset_name`, like any other clip.
