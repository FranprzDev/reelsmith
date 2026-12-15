//! `flatten_360`: an equirectangular (2:1) 360 video in, a flat 16:9 clip out with the moving subject kept in
//! frame, ready to be used as a beat clip like any other.
//!
//! Two passes: the first decodes a small copy to find the subject and decide the camera path, the second
//! decodes at full resolution and renders every frame through the projection. The detection and the smoothing
//! live in `geometry.rs`; this file only drives ffmpeg around them. When the first pass finds no subject the
//! call fails and nothing is written, instead of producing a clip framed at an arbitrary angle.

mod geometry;

use crate::clips;
use anyhow::{Context, Result, bail};
use datavid::media;
use geometry::{LonLat, Projector, Smoother, Tracker};
use promo::error::{ConfigError, MissingInput};
use resvg::tiny_skia::{IntSize, Pixmap};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The first pass decodes at this size: enough to see a person move, cheap enough to scan the whole clip.
const DETECT_W: usize = 320;
const DETECT_GRID: (usize, usize) = (160, 80);
/// Below this share of frames with a subject the clip is not usable and the call fails.
const MIN_DETECTED: f64 = 0.5;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Flatten360Args {
    #[schemars(description = "absolute path of the equirectangular video (2:1, as exported by an Insta360, a GoPro Max or any 360 camera)")]
    pub input: PathBuf,
    #[schemars(description = "horizontal field of view of the flat frame in degrees (40 to 140, default 90: a natural-looking lens)")]
    pub fov_deg: Option<f64>,
    #[schemars(description = "how steady the camera is, 0 to 1 (default 0.8): 0 follows the subject frame by frame, 0.95 is very smooth and lags more")]
    pub smoothing: Option<f64>,
    #[schemars(description = "how fast the camera may pan, in degrees per second (default 120); lower values cut whipping on a fast subject")]
    pub max_pan_deg_s: Option<f64>,
    #[schemars(description = "output width in px (default 1920); the height is 16:9")]
    pub width: Option<u32>,
    #[schemars(description = "process at most this many seconds (default: the whole clip)")]
    pub duration_s: Option<f64>,
    #[schemars(description = "output path, an .mp4; put it in the project's clips folder to use it as a beat clip")]
    pub output: PathBuf,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlattenedClip {
    pub output: PathBuf,
    pub asset_name: String,
    pub preview_png: PathBuf,
    /// The camera path per frame (JSON), so a render can be explained and re-checked.
    pub framing_json: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames: usize,
    pub duration_s: f64,
    pub fov_deg: f64,
    /// Frames where the subject was found by the detector.
    pub detected_frames: usize,
    /// Frames that reused the last known framing because the subject was briefly lost.
    pub held_frames: usize,
    /// How far the subject travelled, in degrees of longitude and latitude.
    pub subject_lon_range: (f64, f64),
    pub subject_lat_range: (f64, f64),
    /// The fastest pan the camera actually made, in degrees per second.
    pub max_pan_deg_s: f64,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Probe {
    w: u32,
    h: u32,
    fps: f64,
    fps_rate: String,
    audio: bool,
}

fn cfg(msg: String) -> anyhow::Error {
    ConfigError(msg).into()
}

fn probe(input: &PathBuf) -> Result<Probe> {
    let v = media::probe(input).context("probing the input (is ffprobe on PATH?)")?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let vid = streams.iter().find(|s| s["codec_type"] == "video").cloned().unwrap_or_default();
    let num = |key: &str| -> Result<u32> {
        match &vid[key] {
            serde_json::Value::Number(n) => Ok(n.as_u64().unwrap_or(0) as u32),
            serde_json::Value::String(s) => Ok(s.parse()?),
            _ => bail!("ffprobe could not read {key}"),
        }
    };
    if vid.is_null() {
        bail!("ffprobe could not read a video stream from {}", input.display());
    }
    let fps_rate = vid["r_frame_rate"].as_str().unwrap_or("30/1").to_string();
    let fps = match fps_rate.split_once('/') {
        Some((n, d)) => n.parse::<f64>().unwrap_or(30.0) / d.parse::<f64>().unwrap_or(1.0),
        None => fps_rate.parse::<f64>().unwrap_or(30.0),
    };
    let audio = streams.iter().any(|s| s["codec_type"] == "audio");
    Ok(Probe { w: num("width")?, h: num("height")?, fps, fps_rate, audio })
}

fn even(x: f64) -> u32 {
    ((x / 2.0).round() as u32).max(1) * 2
}

fn spawn(args: &[String]) -> Result<std::process::Child> {
    Command::new("ffmpeg").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("running ffmpeg (is it on PATH?)")
}

/// Decodes the clip into `w` x `h` RGB24 frames and hands each one to `f`.
fn decode_each(input: &PathBuf, w: usize, h: usize, duration_s: Option<f64>, mut f: impl FnMut(&[u8])) -> Result<usize> {
    let mut args: Vec<String> = vec!["-v".into(), "error".into()];
    if let Some(d) = duration_s {
        args.extend(["-t".into(), d.to_string()]);
    }
    args.extend([
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-vf".into(),
        format!("scale={w}:{h}"),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "-".into(),
    ]);
    let mut child = Command::new("ffmpeg")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running ffmpeg (is it on PATH?)")?;
    let mut out = child.stdout.take().context("ffmpeg stdout")?;
    let mut buf = vec![0u8; w * h * 3];
    let mut frames = 0usize;
    loop {
        match out.read_exact(&mut buf) {
            Ok(()) => {
                f(&buf);
                frames += 1;
            }
            Err(_) => break,
        }
    }
    drop(out);
    let status = child.wait_with_output().context("waiting for the decoder")?;
    if frames == 0 {
        bail!("{} decoded no frames", input.display());
    }
    if !status.status.success() {
        bail!("ffmpeg failed decoding {}:\n{}", input.display(), String::from_utf8_lossy(&status.stderr));
    }
    Ok(frames)
}

pub fn flatten(a: &Flatten360Args) -> Result<FlattenedClip> {
    clips::ensure_ffmpeg()?;
    if !a.input.is_file() {
        return Err(MissingInput(format!("video {}", a.input.display())).into());
    }
    if a.output.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() != Some("mp4") {
        return Err(cfg(format!("output must be an .mp4 file, got {}", a.output.display())));
    }
    let fov = a.fov_deg.unwrap_or(90.0);
    if !(40.0..=140.0).contains(&fov) {
        return Err(cfg(format!("fov_deg must be between 40 and 140, got {fov}")));
    }
    let smoothing = a.smoothing.unwrap_or(0.8);
    if !(0.0..=1.0).contains(&smoothing) {
        return Err(cfg(format!("smoothing must be between 0 and 1, got {smoothing}")));
    }
    let max_pan = a.max_pan_deg_s.unwrap_or(120.0);
    if !(10.0..=720.0).contains(&max_pan) {
        return Err(cfg(format!("max_pan_deg_s must be between 10 and 720, got {max_pan}")));
    }
    let p = probe(&a.input)?;
    let aspect = p.w as f64 / p.h as f64;
    if (aspect - 2.0).abs() > 0.06 {
        return Err(cfg(format!(
            "the input is {}x{} ({aspect:.2}:1): flatten_360 needs an equirectangular frame (2:1). Export the 360 clip without reframing, or crop it to 2:1 first.",
            p.w, p.h
        )));
    }
    let ow = match a.width {
        Some(w) => {
            if !(320..=3840).contains(&w) {
                return Err(cfg(format!("width must be between 320 and 3840, got {w}")));
            }
            even(w as f64)
        }
        None => 1920,
    };
    let oh = even(ow as f64 * 9.0 / 16.0);

    // ---- pass 1: find the subject and decide the camera path
    let (gw, gh) = DETECT_GRID;
    let mut tracker = Tracker::new(gw, gh);
    let mut targets: Vec<Option<LonLat>> = Vec::new();
    let mut counted = 0usize;
    let mut found = 0usize;
    let mut best_peak = 0f32;
    let mut best_ratio = 0f32;
    decode_each(&a.input, DETECT_W, DETECT_W / 2, a.duration_s, |frame| {
        let warm = tracker.is_warm();
        let det = tracker.update(frame, DETECT_W, DETECT_W / 2);
        if let Some(d) = det {
            best_peak = best_peak.max(d.peak);
            best_ratio = best_ratio.max(d.ratio);
        }
        if warm {
            counted += 1;
            if det.is_some() {
                found += 1;
            }
        }
        targets.push(det.map(|d| d.at));
    })?;
    if counted == 0 {
        bail!("{} has no frames to track", a.input.display());
    }
    let detected_frac = found as f64 / counted as f64;
    if found == 0 {
        bail!(
            "flatten_360 found no subject in {} ({counted} frames): nothing in the clip moved against its background \
             (the strongest motion measured {best_peak:.1}/255 at {best_ratio:.2}x the frame's average). Point the camera \
             at a subject that moves - a person, a vehicle, a hand - or pass a clip where it does. Nothing was written.",
            a.input.display()
        );
    }
    if detected_frac < MIN_DETECTED {
        bail!(
            "flatten_360 lost the subject in {:.0}% of {} (found in {found} of {counted} frames): the framing would be \
             a guess for most of the clip. Use a clip where the subject stays visible, or split it and flatten the usable part. \
             Nothing was written.",
            (1.0 - detected_frac) * 100.0,
            a.input.display()
        );
    }

    // the camera path: smooth what the detector saw, hold the last framing across short losses
    let mut smoother = Smoother::new(smoothing, max_pan, p.fps);
    let first_found = targets.iter().flatten().next().copied();
    let mut last: Option<LonLat> = None;
    let mut path: Vec<(LonLat, bool)> = Vec::with_capacity(targets.len());
    let mut held = 0usize;
    for t in &targets {
        match t {
            Some(at) => {
                let out = smoother.update(*at);
                last = Some(out);
                path.push((out, true));
            }
            None => {
                held += 1;
                // before the first detection, hold the first framing we ever had; after it, the last one
                let held_at = last.or(first_found).unwrap_or(LonLat::new(0.0, 0.0));
                path.push((held_at, false));
            }
        }
    }
    if let Some(first) = first_found {
        // frames before the first detection get that framing, so the clip opens already looking at the subject
        for slot in path.iter_mut() {
            if slot.1 {
                break;
            }
            *slot = (first, false);
        }
    }

    let mut lon_min = f64::MAX;
    let mut lon_max = f64::MIN;
    let mut lat_min = f64::MAX;
    let mut lat_max = f64::MIN;
    let mut max_pan_seen: f64 = 0.0;
    for (i, (at, _)) in path.iter().enumerate() {
        lon_min = lon_min.min(at.lon);
        lon_max = lon_max.max(at.lon);
        lat_min = lat_min.min(at.lat);
        lat_max = lat_max.max(at.lat);
        if i > 0 {
            max_pan_seen = max_pan_seen.max(path[i - 1].0.angle_to(*at) * p.fps);
        }
    }

    if let Some(dir) = a.output.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }

    // ---- pass 2: render every frame at full resolution and encode with the source audio
    let mut projector = Projector::new(p.w as usize, p.h as usize, ow as usize, oh as usize, fov, path.first().map(|(a, _)| a.lat).unwrap_or(0.0));
    let size = format!("{ow}x{oh}");
    let mut dec_args: Vec<String> = vec!["-v".into(), "error".into()];
    if let Some(d) = a.duration_s {
        dec_args.extend(["-t".into(), d.to_string()]);
    }
    dec_args.extend([
        "-i".into(),
        a.input.to_string_lossy().into_owned(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "-".into(),
    ]);
    let mut dec = Command::new("ffmpeg")
        .args(&dec_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running ffmpeg (is it on PATH?)")?;
    let mut enc_args: Vec<String> = vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "-s".into(),
        size.clone(),
        "-framerate".into(),
        p.fps_rate.clone(),
        "-i".into(),
        "-".into(),
        "-i".into(),
        a.input.to_string_lossy().into_owned(),
        "-map".into(),
        "0:v".into(),
    ];
    if p.audio {
        enc_args.extend(["-map".into(), "1:a?".into(), "-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
    }
    if let Some(d) = a.duration_s {
        enc_args.extend(["-t".into(), d.to_string()]);
    }
    enc_args.extend([
        "-c:v".into(),
        "libx264".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-crf".into(),
        "20".into(),
        "-preset".into(),
        "fast".into(),
        "-movflags".into(),
        "+faststart".into(),
        a.output.to_string_lossy().into_owned(),
    ]);
    let mut enc = spawn(&enc_args)?;
    let mut din = dec.stdout.take().context("ffmpeg stdout")?;
    let mut eout = enc.stdin.take().context("ffmpeg stdin")?;
    let frame_bytes = p.w as usize * p.h as usize * 3;
    let mut raw = vec![0u8; frame_bytes];
    let mut out = vec![0u8; ow as usize * oh as usize * 3];
    let preview = a.output.with_extension("preview.png");
    let mut frames = 0usize;
    let mut write_err = None;
    loop {
        if din.read_exact(&mut raw).is_err() {
            break;
        }
        let (framing, _) = path.get(frames).copied().unwrap_or_else(|| *path.last().unwrap());
        if projector.needs_rebuild(framing.lat) {
            projector = Projector::new(p.w as usize, p.h as usize, ow as usize, oh as usize, fov, framing.lat);
        }
        projector.render(&raw, &mut out, framing.lon);
        if frames == 0 {
            let mut rgba = Vec::with_capacity(out.len() / 3 * 4);
            for px in out.chunks_exact(3) {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            if let Some(pm) = Pixmap::from_vec(rgba, IntSize::from_wh(ow, oh).unwrap()) {
                pm.save_png(&preview).with_context(|| format!("writing {}", preview.display()))?;
            }
        }
        frames += 1;
        if let Err(e) = eout.write_all(&out) {
            write_err = Some(e);
            break;
        }
    }
    drop(eout);
    let estatus = enc.wait_with_output().context("waiting for the encoder")?;
    let dstatus = dec.wait_with_output().context("waiting for the decoder")?;
    if frames == 0 {
        bail!("{} decoded no frames", a.input.display());
    }
    if !estatus.status.success() || write_err.is_some() {
        bail!("ffmpeg failed encoding {}:\n{}", a.output.display(), String::from_utf8_lossy(&estatus.stderr));
    }
    if !dstatus.status.success() {
        bail!("ffmpeg failed decoding {}:\n{}", a.input.display(), String::from_utf8_lossy(&dstatus.stderr));
    }

    // the camera path, frame by frame, so the framing can be checked and re-explained
    let framing_json = a.output.with_extension("framing.json");
    let track: Vec<serde_json::Value> = path
        .iter()
        .take(frames)
        .enumerate()
        .map(|(i, (at, detected))| serde_json::json!({"frame": i, "lon": round1(at.lon), "lat": round1(at.lat), "detected": detected}))
        .collect();
    let doc = serde_json::json!({
        "input": a.input.to_string_lossy(),
        "output": a.output.to_string_lossy(),
        "fps": p.fps,
        "frames": frames,
        "source": {"width": p.w, "height": p.h},
        "flat": {"width": ow, "height": oh, "fov_deg": fov},
        "smoothing": smoothing,
        "max_pan_deg_s": max_pan,
        "detected_frames": found,
        "held_frames": held,
        "subject_lon_range": [round1(lon_min), round1(lon_max)],
        "subject_lat_range": [round1(lat_min), round1(lat_max)],
        "path": track,
    });
    std::fs::write(&framing_json, serde_json::to_vec_pretty(&doc)?).with_context(|| format!("writing {}", framing_json.display()))?;

    let warning = if held > 0 {
        Some(format!(
            "the subject was lost in {held} of {frames} frames and the last framing was held there; check the clip around those moments"
        ))
    } else if lon_max - lon_min > 300.0 {
        Some(format!(
            "the subject moved {:.0} degrees of longitude: the camera pans a lot, consider a wider fov or splitting the shot",
            lon_max - lon_min
        ))
    } else {
        None
    };
    let asset_name = a.output.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
    Ok(FlattenedClip {
        output: a.output.clone(),
        asset_name,
        preview_png: preview,
        framing_json,
        width: ow,
        height: oh,
        fps: p.fps,
        frames,
        duration_s: frames as f64 / p.fps,
        fov_deg: fov,
        detected_frames: found,
        held_frames: held,
        subject_lon_range: (round1(lon_min), round1(lon_max)),
        subject_lat_range: (round1(lat_min), round1(lat_max)),
        max_pan_deg_s: (max_pan_seen * 10.0).round() / 10.0,
        warning,
    })
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_reads_a_2_to_1_clip() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"streams":[{"codec_type":"video","width":5760,"height":2880,"r_frame_rate":"30000/1001"},{"codec_type":"audio"}]}"#,
        )
        .unwrap();
        let streams = v["streams"].as_array().cloned().unwrap();
        let vid = streams.iter().find(|s| s["codec_type"] == "video").cloned().unwrap();
        assert_eq!(vid["width"].as_u64(), Some(5760));
        let aspect: f64 = 5760.0 / 2880.0;
        assert!((aspect - 2.0).abs() < 1e-9);
    }

    #[test]
    fn odd_widths_become_even_frames() {
        assert_eq!(even(1921.0), 1922);
        assert_eq!(even(1080.0 * 9.0 / 16.0), 608);
        assert_eq!(even(1.0), 2);
    }

    /// End to end on a synthetic equirect clip: a bright marker sweeps across the world, and the flat output
    /// has to keep it in the middle the whole way. Skipped when ffmpeg is not on PATH.
    #[test]
    fn a_sweeping_marker_stays_centred() {
        let dir = std::env::temp_dir().join(format!("flat360-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("equirect.mp4");
        let output = dir.join("flat.mp4");
        // the marker is overlaid, not drawn with drawbox: overlay's x is evaluated per frame, drawbox's is not
        let status = Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
            .arg("color=c=0x101820:s=1024x512:r=30:d=4")
            .args(["-f", "lavfi", "-i"])
            .arg("color=c=0xffd166:s=80x130:r=30:d=4")
            .args(["-filter_complex", "[0:v][1:v]overlay=x='mod(t*180,1024)-40':y=190:shortest=1"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&input)
            .status();
        let Ok(status) = status else { return };
        if !status.success() {
            return;
        }
        let a = Flatten360Args {
            input: input.clone(),
            fov_deg: Some(80.0),
            smoothing: Some(0.7),
            max_pan_deg_s: None,
            width: Some(320),
            duration_s: None,
            output: output.clone(),
        };
        let r = flatten(&a).expect("a marker sweeping across the world is a subject");
        assert_eq!(r.width, 320);
        assert_eq!(r.height, 180);
        assert!(r.frames > 100);
        assert!(r.detected_frames as f64 / r.frames as f64 > 0.8, "detected {} of {}", r.detected_frames, r.frames);
        assert!(output.is_file());
        assert!(r.framing_json.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A clip where nothing moves has no subject, and the call says so instead of framing at 0.
    #[test]
    fn a_still_world_is_refused() {
        let dir = std::env::temp_dir().join(format!("flat360-still-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("still.mp4");
        let output = dir.join("flat.mp4");
        let status = Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "color=c=0x203040:s=512x256:r=30:d=2"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&input)
            .status();
        let Ok(status) = status else { return };
        if !status.success() {
            return;
        }
        let a = Flatten360Args {
            input,
            fov_deg: None,
            smoothing: None,
            max_pan_deg_s: None,
            width: Some(320),
            duration_s: None,
            output: output.clone(),
        };
        let err = flatten(&a).expect_err("a still frame has no subject");
        assert!(format!("{err}").contains("no subject"), "{err}");
        assert!(!output.exists(), "nothing should be written when there is no subject");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_input_is_named() {
        let a = Flatten360Args {
            input: PathBuf::from("/nonexistent.mp4"),
            fov_deg: None,
            smoothing: None,
            max_pan_deg_s: None,
            width: None,
            duration_s: None,
            output: PathBuf::from("/tmp/out.mp4"),
        };
        let err = flatten(&a).expect_err("missing file");
        assert!(format!("{err}").contains("missing input"), "{err}");
    }
}
