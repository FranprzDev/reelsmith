# Changelog

Notable changes to Reelsmith. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
versions follow [Semantic Versioning](https://semver.org/).

## [0.4.2] - 2026-12-16

### Added

- **`--preview-px N`**: the preview at another short side than 360, for a faster check. Rendering the preview at 240
  instead of 360 measured **-30% of the wall clock** on a whole build (bench 49703627940, 5 runs, four configs), because
  the renderer's cost is per pixel. The default does not change: `--preview` is still 360p, and the smaller preview gets
  its own build directory and output name so the two never mix. What it costs is sharpness; that is why it is a flag.

### Changed

- **The audio stage does about 30% less work per step**: the bed's voices are built in one pass instead of through a
  temporary time vector, each pluck note is synthesised once instead of hundreds of times per render, and the pad's
  harmonic sum and the 4x resampler spread their per-sample work over the cores. `a.score` and the limiter steps are
  each about 30% cheaper (measured per step, same machine, same clips).
- **A build can now say where its time goes**: with `--json`, the audio stage reports `a.score`, `a.master` and the
  limiter's parts, and the render stage reports `render.svg`, `render.raster`, `render.parse` and `render.pixels`. A
  slow build no longer needs a guess.

### Notes

- **The 50% render target was not reached, and the reason is measured**: the render's time is inside the `fframes`
  rasteriser, and it scales with output pixels rather than with what a frame draws. Dropping the plate image saves
  nothing measurable, the overlays 1.7-4.3%, the captions 3%, and a frame with nothing in it still costs ~95% of the
  raster. Caching the per-frame parse was measured at ~1% of the render and rejected. The measurements, including the
  experiments that were dropped, are in `docs/PERFORMANCE_0.5.0.md`.

## [0.4.1] - 2026-12-15

### Added

- **A second Linux archive for older distributions**: `reelsmith-<version>-x86_64-unknown-linux-gnu-glibc235.tar.gz` is
  built on Ubuntu 22.04 and links against glibc 2.35, so it starts on Ubuntu 22.04, Debian 12 and RHEL 9. The archive
  built on 24.04 stays the default for current distributions.

### Notes

- Everything else is 0.4.0; see below.

## [0.4.0] - 2026-12-15

Everything merged since 0.3.1 (2026-11-11): the end of JavaScript in the render path, 360 footage, the agent memory
and the November fixes.

### Added

- **`flatten_360`**: an equirectangular (2:1) 360 clip (Insta360, GoPro Max, a phone in panorama video) becomes a flat
  16:9 `.mp4` that follows the moving subject, with the original audio, a PNG preview and the per-frame camera path as
  JSON. The subject is found with a running background model, its direction is smoothed on the unit sphere (so the
  seam at ±180° is crossed the short way, never the long way round) and the pan is capped in degrees per second. A clip
  where nothing moves against its background has no subject: the call fails with the measurement it made and writes
  nothing, instead of framing at an angle nobody asked for. `examples/flat360/` builds a synthetic 360 clip to try it
  without a camera.
- **Agent memory**: `memory_load` returns the project's memory guide plus the lessons saved from earlier videos and
  review rounds; `memory_offload` saves one after a render or an owner correction; `memory_guide` rewrites the strategy
  when the lessons repeat or stop helping. The memory lives in `<project>/memory` as plain Markdown.
- **`anatomy` skill** bundled for isometric explainer figures (`.agents/skills/anatomy`, MIT, upstream revision pinned
  in `UPSTREAM.md`), with `docs/ANATOMY.md` covering the figure-to-video handoff and a CI job that runs its own tests.

### Changed

- **No JavaScript in the render path.** `morph_svg` runs a native Rust port of flubber (the JS goldens are kept as
  parity tests), and the HyperFrames engine is retired: `engine = "hyperframes"` is accepted as a silent alias of
  fframes. Building a video no longer needs Node or a JS runtime.
- The Mermaid renderer (Pele) is still embedded and runs in-process inside the binary. It is the only JavaScript left,
  it needs no Node, and it is what makes `draw_diagram` accept every Mermaid 12.1 diagram type.

### Fixed

- **Sample motion overlays were invisible**: `badge.mov` and `cta.mov` decoded with alpha 0 on every frame (60 and 120
  frames). `drawbox` writes RGB but leaves the input alpha plane untouched, so boxes drawn over transparent black kept
  alpha 0; `replace=1` writes alpha as well. The transparent background and the fade-in are unchanged. Verified on
  ffmpeg 4.4 and 8.1: badge alpha 206/255 average over 60 frames, cta 17/255 over 120 (the box's area fraction).

### Performance

- Plates: fast lossless intermediate PNG compression, and uncached crop measurements in parallel.
- Captions: the frame XML is written without temporary buffers.

### Not in this release

- Remotion was added as a third render engine and reverted within the window (PRs #87 and #88); it is not part of 0.4.0.

## Earlier versions

- **0.3.1** (2026-11-11): optimization batch (audio decoding, morph font scan, ASCII kernels, mux, SVG escaping,
  caption width), with a measured report.
- **0.3.0** (2026-11-11): optional sampled SoundFont music palettes (acoustic, cinematic, funk) and brief-driven
  music direction.
- **0.2.x** (2026-11-08 to 2026-11-10): `morph_svg`, four release targets, and validation fixes around briefs, music
  and failed renders.
- **0.1.0** (2026-11-04): first public release, binaries for Windows, Linux and macOS arm64.
