use anyhow::{Context, Result};
use fframes::{AudioMap, Color, CpuFrameRenderer, Duration, FFramesContext, Frame, Previewer, Svgr, Video};
use crate::config::{Aspect, Res};
use crate::encode::Backend;
use crate::frame::FrameBuilder;
use crate::plan::{Plan, file_fingerprint, key_of};
use crate::pool;
use crate::progress::{Events, Stage};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const PART_EXT: &str = "mp4";
const PART_CODEC: &str = "h264-rgba-v1";
const CHUNK_ENV: &str = "PROMO_CHUNK";

#[derive(serde::Serialize, serde::Deserialize)]
struct ChunkRequest {
    start: usize,
    end: usize,
    resolution: Res,
}

/// set on the child process that hands a frame range to the fframes CLI
pub const PASSTHROUGH: &str = "PROMO_PASSTHROUGH";
/// the child reads the resolved plan from this file
pub const PLAN_ENV: &str = "PROMO_PLAN";
/// the child's media folder (the chunk's rasters)
pub const MEDIA_ENV: &str = "PROMO_MEDIA";
/// write every frame's SVG into this folder (debugging)
pub const DUMP_ENV: &str = "PROMO_DUMP_SVG";
/// the child writes where its frame time went into this file
const TIMING_ENV: &str = "PROMO_FRAME_TIMING";

/// nanoseconds spent building frame documents in this process; the chunk renderer is one process per chunk, so this
/// only ever holds that chunk's total and needs no synchronisation beyond an atomic add
static DOC_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct PromoVideo<const W: usize, const H: usize> {
    fb: FrameBuilder,
}

impl<const W: usize, const H: usize> Video for PromoVideo<W, H> {
    const FPS: usize = crate::config::FPS;
    const WIDTH: usize = W;
    const HEIGHT: usize = H;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(self.fb.plan.frames())
    }

    fn audio(&self) -> AudioMap<'_> {
        // the mastered mix (build/audio.wav) is muxed once after the chunks are joined
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let built = std::time::Instant::now();
        let doc = self.fb.document(frame.global_index);
        DOC_NS.fetch_add(built.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        if let Some(d) = std::env::var_os(DUMP_ENV) {
            let _ = std::fs::write(Path::new(&d).join(format!("f{:05}.svg", frame.global_index)), &doc);
        }
        Svgr::from(doc)
    }
}

fn stream_frames<'m, const W: usize, const H: usize>(fb: FrameBuilder, mp: &'m dyn fframes::MediaProvider<'m>) -> Result<ExitCode> {
    let video = PromoVideo::<W, H> { fb };
    let request: ChunkRequest = serde_json::from_str(&std::env::var(CHUNK_ENV).context("PROMO_CHUNK is not set")?)?;
    anyhow::ensure!(request.start < request.end && request.end <= video.fb.plan.frames(), "invalid chunk frame range");
    let options = fframes::RenderOptions { media: Some(mp), scale_resolution: request.resolution.scale(), ..Default::default() };
    let mut previewer = Previewer::new(&video, &options)?;
    let mut renderer = CpuFrameRenderer::default();
    let mut stdout = std::io::stdout().lock();
    let clock = std::time::Instant::now();
    for frame in request.start..request.end {
        stdout.write_all(&previewer.render(frame, &mut renderer)?.pixels)?;
    }
    stdout.flush()?;
    if let Some(path) = std::env::var_os(TIMING_ENV) {
        // frames, whole-frame time and the part of it spent building the SVG: the rest is fframes' parse and raster
        let frames = request.end - request.start;
        let total_ns = clock.elapsed().as_nanos() as u64;
        let doc_ns = DOC_NS.load(std::sync::atomic::Ordering::Relaxed);
        let parse_ns = fframes::PARSE_NS.load(std::sync::atomic::Ordering::Relaxed);
        let raster_ns = fframes::RASTER_NS.load(std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::write(path, format!("{{\"frames\":{frames},\"total_ns\":{total_ns},\"doc_ns\":{doc_ns},\"parse_ns\":{parse_ns},\"raster_ns\":{raster_ns}}}"));
    }
    Ok(ExitCode::SUCCESS)
}

/// The fframes CLI on the plan in `PROMO_PLAN`, with the media folder in `PROMO_MEDIA`.
pub fn passthrough() -> Result<ExitCode> {
    let plan = Plan::load_json(Path::new(&std::env::var(PLAN_ENV).context("PROMO_PLAN is not set")?))?;
    let mdir = PathBuf::from(std::env::var(MEDIA_ENV).context("PROMO_MEDIA is not set")?);
    let media = fframes::MediaDirectory::read_folder(&mdir).with_context(|| format!("media folder {}", mdir.display()))?;
    let mp = media.process_media_source().map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let fb = FrameBuilder::new(plan)?;
    match fb.plan.aspect {
        Aspect::Vertical => stream_frames::<1080, 1920>(fb, &mp),
        Aspect::Horizontal => stream_frames::<1920, 1080>(fb, &mp),
        Aspect::Square => stream_frames::<1080, 1080>(fb, &mp),
    }
}

pub fn chunks_dir(p: &Plan, r: Res) -> PathBuf {
    p.build_dir.join(format!("chunks_{}", r.tag()))
}

/// frame ranges of `chunk_frames` each (the last one shorter)
pub fn ranges(p: &Plan, chunk_frames: usize) -> Vec<(usize, usize)> {
    let n = p.frames();
    let k = n.div_ceil(chunk_frames.max(1));
    (0..k).map(|i| (n * i / k, n * (i + 1) / k)).collect()
}

fn stamp(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_default()
}

/// what a chunk's pixels depend on
fn chunk_key(fb: &FrameBuilder, r: Res, a: usize, b: usize, backend: &Backend) -> String {
    use std::hash::Hasher;
    let p = &fb.plan;
    let fd = p.frames_dir(r);
    let (w, h) = p.out_size(r);
    let mut hsh = std::collections::hash_map::DefaultHasher::new();
    let header = format!("{PART_CODEC} {} {w}x{h} {} {:?} {:?}", r.tag(), p.fps, backend.encoder.args(r, w, h, p.fps), backend.device);
    hsh.write(header.as_bytes());
    for (i, sh) in p.shots.iter().enumerate() {
        if p.fi(sh.t0) < b && p.fi(sh.t1) > a {
            let st = stamp(&fd, &format!(".shot_{i:03}"));
            hsh.write(st.as_bytes());
        }
    }
    for (i, o) in p.overlays.iter().enumerate() {
        if p.fi(o.t0) < b && p.fi(o.t1) > a {
            let st = stamp(&fd, &format!(".ov_{i:02}"));
            hsh.write(st.as_bytes());
        }
    }
    if fb.font.is_some() {
        hsh.write(p.font.display().to_string().as_bytes());
    }
    for f in a..b {
        let svg = fb.svg(f);
        hsh.write(svg.as_bytes());
    }
    hsh.write_u8(0xff);
    format!("{:016x}", hsh.finish())
}

/// Render chunk `k` (frames `a..b`) unless it is current; a killed render is retried `retries` times.
pub fn render_chunk(fb: &FrameBuilder, r: Res, k: usize, (a, b): (usize, usize), retries: usize, backend: &Backend) -> Result<(PathBuf, bool)> {
    let p = &fb.plan;
    let work = chunks_dir(p, r);
    std::fs::create_dir_all(&work)?;
    let part = work.join(format!("part_{k:03}.{PART_EXT}"));
    let key_file = work.join(format!("part_{k:03}.key"));
    let key = chunk_key(fb, r, a, b, backend);
    if part.exists() && std::fs::read_to_string(&key_file).is_ok_and(|s| s == key) {
        return Ok((part, false));
    }
    let media = work.join(format!("media_{k:03}"));
    let _ = std::fs::remove_dir_all(&media);
    std::fs::create_dir_all(&media)?;
    let src = p.frames_dir(r);
    let mut names: Vec<String> = (a..b).flat_map(|f| p.rasters_at(f)).collect();
    names.sort();
    names.dedup();
    for nm in &names {
        let from = src.join(nm);
        anyhow::ensure!(from.exists(), "frame raster {nm} is missing (run `promo plate`)");
        if std::fs::hard_link(&from, media.join(nm)).is_err() {
            std::fs::copy(&from, media.join(nm))?;
        }
    }
    if fb.font.is_some() {
        std::fs::copy(&p.font, media.join(p.font.file_name().unwrap()))?;
    }
    let timing = work.join(format!("part_{k:03}.timing.json"));
    let _ = std::fs::remove_file(&timing);
    let tmp = work.join(format!("part_{k:03}.tmp.{PART_EXT}"));
    let log = work.join(format!("part_{k:03}.log"));
    let mut last = String::new();
    for attempt in 1..=retries.max(1) {
        let _ = std::fs::remove_file(&tmp);
        let mut producer = Command::new(std::env::current_exe()?)
            .env(PASSTHROUGH, "1")
            .env(PLAN_ENV, p.plan_json())
            .env(MEDIA_ENV, &media)
            .env(CHUNK_ENV, serde_json::to_string(&ChunkRequest { start: a, end: b, resolution: r })?)
            .env(TIMING_ENV, &timing)
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(&log)?)
            .spawn()?;
        let (w, h) = p.out_size(r);
        let mut args = vec!["-hide_banner".to_string(), "-v".into(), "error".into(), "-y".into()];
        args.extend(backend.encoder.input_args(backend.device.as_deref()));
        args.extend(["-f".into(), "rawvideo".into(), "-pixel_format".into(), "rgba".into(), "-video_size".into(), format!("{w}x{h}"), "-framerate".into(), p.fps.to_string(), "-i".into(), "pipe:0".into(), "-an".into(), "-frames:v".into(), (b - a).to_string()]);
        let tail = backend.encoder.filter_tail();
        if !tail.is_empty() {
            args.extend(["-vf".into(), tail.trim_start_matches(',').into()]);
        }
        args.extend(backend.encoder.args(r, w, h, p.fps));
        args.push(tmp.display().to_string());
        let encoder = Command::new("ffmpeg")
            .args(args)
            .stdin(producer.stdout.take().context("the chunk renderer has no pixel stream")?)
            .stdout(Stdio::null())
            .stderr(std::fs::OpenOptions::new().append(true).open(&log)?)
            .spawn();
        let st = match encoder {
            Ok(mut encoder) => match encoder.wait() {
                Ok(status) => status,
                Err(error) => {
                    let _ = encoder.kill();
                    let _ = encoder.wait();
                    let _ = producer.kill();
                    let _ = producer.wait();
                    return Err(error.into());
                }
            },
            Err(error) => {
                let _ = producer.kill();
                let _ = producer.wait();
                return Err(error.into());
            }
        };
        if !st.success() {
            let _ = producer.kill();
        }
        let rendered = producer.wait()?;
        if st.success() && rendered.success() && tmp.exists() {
            std::fs::rename(&tmp, &part)?;
            std::fs::write(&key_file, &key)?;
            let _ = std::fs::remove_dir_all(&media);
            return Ok((part, true));
        }
        last = format!("chunk {k} (frames {a}..{b}) attempt {attempt}: {st} (log {})", log.display());
        eprintln!("render: {last}");
    }
    anyhow::bail!("render failed: {last}")
}

/// Every chunk (or only `only`), `jobs` fframes processes at a time. Returns the parts in order.
/// per-frame milliseconds spent building the SVG and everything else (fframes' parse, raster and composite), summed
/// over the chunks' own reports: this is where a render's time goes, before anything is changed
pub fn report_frame_timings(p: &Plan, r: Res, ev: &Events) {
    let work = chunks_dir(p, r);
    let (mut frames, mut total_ns, mut doc_ns, mut parse_ns, mut raster_ns) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let entries = match std::fs::read_dir(&work) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".timing.json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        frames += v["frames"].as_u64().unwrap_or(0);
        total_ns += v["total_ns"].as_u64().unwrap_or(0);
        doc_ns += v["doc_ns"].as_u64().unwrap_or(0);
        parse_ns += v["parse_ns"].as_u64().unwrap_or(0);
        raster_ns += v["raster_ns"].as_u64().unwrap_or(0);
    }
    if frames == 0 {
        return;
    }
    // seconds of frame work summed over the chunks (CPU, not wall: chunks run in parallel)
    ev.timing("render.svg", doc_ns as f64 / 1e9);
    ev.timing("render.raster", total_ns.saturating_sub(doc_ns) as f64 / 1e9);
    ev.timing("render.parse", parse_ns as f64 / 1e9);
    ev.timing("render.pixels", raster_ns as f64 / 1e9);
}

pub fn render_all(fb: &FrameBuilder, r: Res, chunk_frames: usize, retries: usize, only: Option<usize>, jobs: usize, backend: &Backend, ev: &Events) -> Result<Vec<PathBuf>> {
    let rs = ranges(&fb.plan, chunk_frames);
    let todo: Vec<usize> = (0..rs.len()).filter(|k| only.is_none_or(|o| o == *k)).collect();
    let done = AtomicUsize::new(0);
    let parts = pool::map(jobs, &todo, |&k| {
        let range = rs[k];
        let (part, rendered) = render_chunk(fb, r, k, range, retries, backend)?;
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        ev.log(&format!("render: chunk {}/{} frames {}..{} {}", k + 1, rs.len(), range.0, range.1, if rendered { "rendered" } else { "current" }));
        ev.progress(Stage::Render, n, todo.len());
        Ok(part)
    })?;
    // parts of an older, longer cut must not be joined
    if only.is_none() {
        for e in std::fs::read_dir(chunks_dir(&fb.plan, r))? {
            let p = e?.path();
            let stale = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("part_")).and_then(|n| n.get(..3)).and_then(|n| n.parse::<usize>().ok()).is_some_and(|i| i >= rs.len());
            if stale {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    report_frame_timings(&fb.plan, r, ev);
    Ok(parts)
}

/// What the mux output depends on: every part (content fingerprint), the mastered mix, the cut length and the
/// fixed audio encode settings, plus the destination path.
fn mux_key(p: &Plan, work: &Path, rs: &[(usize, usize)], out: &Path) -> Result<String> {
    let mut s = format!("mux-v2 {} {} {:.6} aac-192k-faststart {}", p.fps, rs.len(), p.seconds, out.display());
    for (k, _) in rs.iter().enumerate() {
        let part = work.join(format!("part_{k:03}.{PART_EXT}"));
        anyhow::ensure!(part.exists(), "chunk {k} is not rendered yet (promo render)");
        s.push_str(&format!(" {k}:{}", key_of(&file_fingerprint(&part))));
    }
    anyhow::ensure!(p.audio_wav().exists(), "no mastered audio yet (promo audio)");
    s.push_str(&format!(" audio:{}", key_of(&file_fingerprint(&p.audio_wav()))));
    Ok(s)
}

/// Join the rendered chunks and mux the mastered audio into `out`. Skips (returns false) when the parts, the mix
/// and the destination are unchanged since the last mux AND the output file is still exactly what that mux wrote -
/// so an externally edited or replaced output is always re-muxed, never kept by mistake.
static MUX_TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn mux_tmp_path(out: &Path) -> PathBuf {
    let parent = out.parent().unwrap_or_else(|| Path::new("."));
    let name = out.file_name().and_then(|n| n.to_str()).unwrap_or("out.mp4");
    let pid = std::process::id();
    let counter = MUX_TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    parent.join(format!("{name}.{pid}.{counter}.tmp.mp4"))
}

/// True when `out` already exists in any form (regular file, hard link, symlink
/// even if dangling, directory, ...). `symlink_metadata` does not follow links,
/// so a dangling symlink still counts as present. Rename is only used for
/// genuinely absent destinations (see `mux`): renaming over an existing path
/// replaces it (new inode, breaking hard links and changing permissions),
/// whereas copying overwrites in place and preserves those semantics (and
/// fails on read-only destinations, as the old behaviour did).
fn out_exists(out: &Path) -> bool {
    // "Exists" here means "not a NotFound": any present entry OR any other
    // metadata error keeps the copy branch, so the rename optimization is
    // used only when symlink_metadata returns NotFound.
    match std::fs::symlink_metadata(out) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
fn out_is_symlink(out: &Path) -> bool {
    std::fs::symlink_metadata(out).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

pub fn mux(p: &Plan, r: Res, chunk_frames: usize, _backend: &Backend, out: &Path) -> Result<bool> {
    let work = chunks_dir(p, r);
    let ranges = ranges(p, chunk_frames);
    let key = mux_key(p, &work, &ranges, out)?;
    let key_file = work.join("mux.key");
    if out.is_file() {
        if let Ok(saved) = std::fs::read_to_string(&key_file) {
            let mut lines = saved.lines();
            if lines.next() == Some(key.as_str()) && lines.next() == Some(crate::plan::file_fingerprint(out).as_str()) {
                return Ok(false);
            }
        }
    }
    let mut list = String::new();
    for (k, &(a, b)) in ranges.iter().enumerate() {
        let part = work.join(format!("part_{k:03}.{PART_EXT}"));
        let path = part.display().to_string().replace('\\', "\\\\").replace('\'', "'\\''");
        list.push_str(&format!("file '{path}'\nduration {:.12}\n", (b - a) as f64 / p.fps as f64));
    }
    std::fs::write(work.join("parts.txt"), list)?;
    anyhow::ensure!(p.audio_wav().exists(), "no mastered audio yet (promo audio)");
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = mux_tmp_path(out);
    let _ = std::fs::remove_file(&tmp);
    let mut args: Vec<String> = ["-f", "concat", "-safe", "0", "-i"].map(String::from).to_vec();
    args.extend([
        work.join("parts.txt").display().to_string(),
        "-i".into(),
        p.audio_wav().display().to_string(),
        "-map".into(),
        "0:v".into(),
        "-map".into(),
        "1:a".into(),
        "-c:v".into(),
        "copy".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-t".into(),
        format!("{:.4}", p.seconds),
        "-movflags".into(),
        "+faststart".into(),
        tmp.display().to_string(),
    ]);
    if let Err(e) = datavid::media::ffmpeg(&args, "the video stream-copy / audio mux") {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // Only a genuinely absent destination may use the rename optimization:
    // renaming over an existing path replaces it (new inode, breaking hard
    // links and changing permissions). For any existing output - symlink even
    // if dangling, regular file, hard link, directory - keep the copy branch,
    // which overwrites in place (preserving inode/hard-link semantics where
    // possible) and fails on read-only destinations as before.
    if out_exists(out) {
        if let Err(e) = std::fs::copy(&tmp, out) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        let _ = std::fs::remove_file(&tmp);
    } else if let Err(e) = std::fs::rename(&tmp, out) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    std::fs::write(&key_file, format!("{key}\n{}", crate::plan::file_fingerprint(out)))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PromoFile;
    use crate::encode::{Backend, Encoder, Gpu};
    use crate::frame::FrameBuilder;
    use crate::plan::{Overrides, Plan};

    fn test_plan() -> Plan {
        let dir = std::env::temp_dir().join(format!("reelsmith-render-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/PixelifySans-Bold.ttf");
        let font = font.to_string_lossy().replace('\\', "/");
        let cfg = format!(
            r#"
[video]
name = "render-parity"
aspect = "9:16"
flashes = [0.0, 0.5, 1.0]

[[shot]]
clip = "clip-a"
dur = 0.6

[[shot]]
clip = "clip-b"
dur = 0.6

[[overlay]]
asset = "overlay"
t0 = 0.1
t1 = 1.1
crop = [0, 0, 100, 50]
x = 10.0
y = 20.0
w = 540.0

[look]
vignette = 0.42
flash_opacity = 0.63
flash_dur = 0.25

[captions]
enabled = true
font = "{font}"
words = [[0.0, "HELLO"], [0.45, "WORLD WIDE"], [1.0, "TAIL"]]
end = 1.2
"#
        );
        let f = PromoFile::from_toml_str(&cfg, &dir).unwrap();
        Plan::resolve(f, &dir.join("render.toml"), &Overrides::default()).unwrap()
    }

    fn backend() -> Backend {
        Backend { encoder: Encoder::X264, gpu: Gpu::None, hw_decode: None, device: None, reason: String::new(), probes: vec![] }
    }

    fn old_chunk_key(fb: &FrameBuilder, r: crate::config::Res, a: usize, b: usize, backend: &Backend) -> String {
        let p = &fb.plan;
        let fd = p.frames_dir(r);
        let (w, h) = p.out_size(r);
        let mut s = format!("{PART_CODEC} {} {w}x{h} {} {:?} {:?}", r.tag(), p.fps, backend.encoder.args(r, w, h, p.fps), backend.device);
        for (i, sh) in p.shots.iter().enumerate() {
            if p.fi(sh.t0) < b && p.fi(sh.t1) > a {
                s.push_str(&stamp(&fd, &format!(".shot_{i:03}")));
            }
        }
        for (i, o) in p.overlays.iter().enumerate() {
            if p.fi(o.t0) < b && p.fi(o.t1) > a {
                s.push_str(&stamp(&fd, &format!(".ov_{i:02}")));
            }
        }
        if fb.font.is_some() {
            s.push_str(&p.font.display().to_string());
        }
        for f in a..b {
            s.push_str(&fb.svg(f));
        }
        key_of(&s)
    }

    #[test]
    fn chunk_key_matches_legacy_concat() {
        let fb = FrameBuilder::new(test_plan()).unwrap();
        let b = backend();
        let n = fb.plan.frames();
        let r = crate::config::Res::Draft;
        for &(a, end) in &[(0usize, 1usize), (0, n), (2, 5), (n.saturating_sub(3), n)] {
            let new = chunk_key(&fb, r, a, end, &b);
            let old = old_chunk_key(&fb, r, a, end, &b);
            assert_eq!(new, old, "range {a}..{end}");
        }
    }

    #[test]
    fn chunk_key_caption_overlay_fixture() {
        let fb = FrameBuilder::new(test_plan()).unwrap();
        let b = backend();
        let new = chunk_key(&fb, crate::config::Res::Preview, 0, fb.plan.frames(), &b);
        let old = old_chunk_key(&fb, crate::config::Res::Preview, 0, fb.plan.frames(), &b);
        assert_eq!(new, old);
    }

    #[test]
    #[ignore = "benchmark: cargo test -p promo --lib render::tests::bench_chunk_key_10k -- --ignored --nocapture"]
    fn bench_chunk_key_10k() {
        use std::hash::Hasher;
        use std::hint::black_box;
        use std::time::Instant;
        let chunk = "a".repeat(8192);
        let chunks: Vec<String> = (0..10_000).map(|_| chunk.clone()).collect();

        let start = Instant::now();
        let mut s = String::with_capacity(chunks.len() * chunk.len());
        for c in &chunks {
            s.push_str(c);
        }
        let old = key_of(&s);
        let old_t = start.elapsed();
        black_box(old);

        let start = Instant::now();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in &chunks {
            h.write(c.as_bytes());
        }
        h.write_u8(0xff);
        let new = format!("{:016x}", h.finish());
        let new_t = start.elapsed();
        black_box(new);

        eprintln!("old concat+hash: {old_t:?}; streaming: {new_t:?}");
    }

    #[test]
    fn mux_tmp_path_parent_matches_out() {
        let out = std::path::Path::new("/tmp/foo/out.mp4");
        let tmp = mux_tmp_path(out);
        assert_eq!(tmp.parent(), out.parent());
    }

    #[test]
    fn mux_tmp_path_unique_across_calls() {
        let out = std::path::Path::new("/tmp/foo/out.mp4");
        let a = mux_tmp_path(out);
        let b = mux_tmp_path(out);
        assert_ne!(a, b);
    }

    #[test]
    fn mux_tmp_path_extension_is_tmp_mp4() {
        let out = std::path::Path::new("/tmp/foo/out.mp4");
        let tmp = mux_tmp_path(out);
        assert!(tmp.to_string_lossy().ends_with(".tmp.mp4"));
    }

    #[test]
    fn out_exists_regular_file_and_absent_path() {
        let dir = std::env::temp_dir().join(format!("outexists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("regular.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(out_exists(&file));
        let absent = dir.join("absent.txt");
        assert!(!out_exists(&absent));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn out_exists_dangling_symlink() {
        let dir = std::env::temp_dir().join(format!("outexistsdangling-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dangling = dir.join("dangling.mp4");
        let _ = std::fs::remove_file(&dangling);
        std::os::unix::fs::symlink("nope.mp4", &dangling).unwrap();
        assert!(out_exists(&dangling));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_output_is_detected() {
        let dir = std::env::temp_dir().join(format!("muxsym-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.mp4");
        std::fs::write(&target, b"x").unwrap();
        let link = dir.join("link.mp4");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(out_is_symlink(&link));
        assert!(!out_is_symlink(&target));
        // dangling relative symlink is still detected
        let dangling = dir.join("dangling.mp4");
        let _ = std::fs::remove_file(&dangling);
        std::os::unix::fs::symlink("nope.mp4", &dangling).unwrap();
        assert!(out_is_symlink(&dangling));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_output_copy_follows_link() {
        let dir = std::env::temp_dir().join(format!("muxsymcopy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.mp4");
        std::fs::write(&target, b"old").unwrap();
        let link = dir.join("link.mp4");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let tmp = dir.join("tmp.mp4");
        std::fs::write(&tmp, b"newbytes").unwrap();
        // emulate the symlink branch
        assert!(std::fs::copy(&tmp, &link).is_ok());
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(std::fs::read(&target).unwrap(), b"newbytes");
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_rename_preserves_old_on_failure() {
        let dir = std::env::temp_dir().join(format!("muxtmp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out.mp4");
        std::fs::write(&out, b"original").unwrap();
        let missing = dir.join("does-not-exist.tmp.mp4");
        let res = std::fs::rename(&missing, &out);
        assert!(res.is_err());
        assert_eq!(std::fs::read(&out).unwrap(), b"original");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
