#!/usr/bin/env bash
# Builds a synthetic 360 clip (an equirectangular frame with a marker sweeping across it) and flattens it with
# flatten_360, so the whole path can be checked without a camera: the marker moves in the 360 frame, and the flat
# output has to keep it in the middle.
#
# usage: examples/flat360/make_and_flatten.sh [output folder] [path to the reelsmith binary]
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=${1:-$here/out}
bin=${2:-$root/target/release/reelsmith}
mkdir -p "$out"

# 2048x1024 is exactly 2:1. The marker is overlaid (overlay's x is evaluated per frame, drawbox's is not), it
# sweeps left to right across the seam, and the fixed band is the horizon.
ffmpeg -y -v error -f lavfi -i "color=c=0x101820:s=2048x1024:r=30:d=6" \
  -f lavfi -i "color=c=0xffd166:s=160x260:r=30:d=6" \
  -filter_complex "[0:v]drawbox=x=0:y=500:w=2048:h=16:color=0x2b4a6f@1:t=fill[bg];[bg][1:v]overlay=x='mod(t*260,2048)-80':y=380:shortest=1" \
  -c:v libx264 -pix_fmt yuv420p "$out/equirect.mp4"

# the same moment without tracking: a fixed 90 degree crop of the same 360 frame, for comparison
ffmpeg -y -v error -ss 3 -i "$out/equirect.mp4" -frames:v 1 \
  -vf "v360=e:flat:yaw=0:pitch=0:h_fov=90:w=1280:h=720" "$out/fixed-crop.png"

python3 "$root/scripts/mcp_call.py" "$bin" flatten_360 \
  "{\"input\": \"$out/equirect.mp4\", \"output\": \"$out/flat.mp4\", \"width\": 1280, \"fov_deg\": 90, \"smoothing\": 0.8}"

ffmpeg -y -v error -i "$out/flat.mp4" -frames:v 1 "$out/flat-first-frame.png"
ffmpeg -y -v error -i "$out/equirect.mp4" -frames:v 1 "$out/equirect-first-frame.png"

echo "equirect: $out/equirect.mp4  (the marker is off-centre)"
echo "flat:     $out/flat.mp4      (the marker is centred for the whole clip)"
echo "frames:   $out/equirect-first-frame.png $out/flat-first-frame.png"
echo "path:     $out/flat.framing.json"
