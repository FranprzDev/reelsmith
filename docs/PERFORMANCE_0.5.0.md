# v0.5.0 performance work

Target: half the render time of a preview build, measured on the same machine and the same clips, not estimated.

## How these numbers are taken

`bench.yml` builds two refs (the "before" and the "after"), renders the same four configs with both on the same runner
and reports medians per config plus the steps inside each stage. Every claim below is a within-run comparison; absolute
seconds are not comparable between runs, because the runner varies by up to 2x between dispatches. Five runs per config
is the default for step-level claims, and the run range is quoted next to the median. Anything under the spread is
called noise, not a win.

The steps inside the audio stage (`a.score`, `a.master`, `a.limit.*`) and the render stage (`render.svg`,
`render.raster`, `render.parse`, `render.pixels`) exist so a claim can name the step it moves instead of the total.

## Where a preview's time goes

Profile of a 360p preview with mixed clip types, 4-core runner, medians:

| step | flat | overlays | captions | three-sixty |
|---|---:|---:|---:|---:|
| audio `a.score` | ~1.0 | ~0.9 | ~0.9 | ~0.5 |
| audio `a.master` | ~1.0 | ~1.2 | ~1.1 | ~1.0 |
| render `render.svg` (our frame documents) | 0.003 | 0.003 | 0.005 | 0.002 |
| render `render.raster` (fframes parse + raster) | 7.4 | 7.8 | 7.7 | 5.2 |

Two facts follow. Audio is one thread against a render pool that takes every core, and the render's cost is not in our
frame documents: it is inside `fframes`, and inside that it is almost entirely rasterisation, not parsing.

## Landed

| change | PR | measured effect |
|---|---|---|
| crate tests for `datavid` and `promo` in CI | #101 | none: the parity guard that makes the rest provable |
| bed voices built in one pass | #102 | `a.score` -10.8% (flat), total inside noise |
| master part timings | #103 | measurement only |
| limiter part timings | #105 | measurement only |
| each bed pluck synthesised once | #106 | `a.score` -9% |
| 4x resample on more than one thread | #107 | `a.limit.upsample` 0.55 -> 0.35 s, total -1.6% |
| pad harmonic sum on more than one thread | #108 | `a.score` -0.35 to -0.45 s |
| render stage split into `render.svg` and `render.raster` | #109 | measurement only |

## Rejected, with the numbers

- **Polyphase `upsample` (#104).** Bit-identical and kept, but the bench could not separate its effect from the
  step-level noise (+-0.2 s at 3 runs): `a.master.limit` moved -0.16 s on flat and +0.22 s on captions in the same run.
- **Leaving the audio thread a core (`jobs - 1` while the mix builds, #110).** Bench 49691637761, 5 runs, medians
  (range): flat 7.23 (7.14-7.46) -> 7.11 (7.10-7.37), overlays 7.69 -> 7.53, captions 7.68 -> 7.60,
  three-sixty 4.93 (4.88-5.00) -> 5.48 (5.45-5.50), total 27.53 -> 27.72. The configs with many chunks gain 1-2%,
  which is the edge of the spread; the 360 render loses 11%, well outside it. Net negative: the pool keeps every core.
- **Caching the per-frame SVG parse in `fframes`.** Measured with a throwaway branch that vendors the crate and times
  `Previewer::render` around `convert_frame` and `renderer.render_tree` (bench 49694051080, 5 runs): `render.parse` is
  0.026-0.124 s against `render.pixels` 4.8-7.5 s, so a parse cache that always hit would save about 1% of the render.
  Do not retry it without a different number.

## Open

The render's cost is rasterising the frame's SVG tree. Which element owns it is being measured by dropping one element
at a time on throwaway branches and reading `render.pixels`: the plate image, the overlay images, the caption with its
filters, the vignette. A fix from that has to keep the pixels identical; if it cannot, it needs a decision, not a PR.
