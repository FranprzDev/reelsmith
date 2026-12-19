//! Media helpers around the `ffmpeg` / `ffprobe` CLIs: run ffmpeg with a readable error, probe a file, measure the
//! loudness of an encoded file (decoded by ffmpeg, measured in Rust with EBU R128), detect black frames, cut a contact
//! sheet and a single frame. Shared by the stories and the promo template so QA means the same thing everywhere.
use crate::audio::master::{Loudness, measure};
use crate::audio::read_wav;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Run `ffmpeg -y -v error <args>`; on failure the error names `what` and carries ffmpeg's stderr.
pub fn ffmpeg<S: AsRef<std::ffi::OsStr>>(args: &[S], what: &str) -> Result<()> {
    let out = Command::new("ffmpeg").args(["-y", "-v", "error"]).args(args).output().context("running ffmpeg (is it on PATH?)")?;
    if !out.status.success() {
        bail!("ffmpeg failed for {what}:\n{}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}

/// `ffprobe -of json` with the format duration and every stream's basic fields.
pub fn probe(file: &Path) -> Result<Value> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration:stream=codec_type,codec_name,width,height,r_frame_rate,nb_frames,sample_rate,channels,pix_fmt", "-of", "json"])
        .arg(file)
        .output()
        .context("running ffprobe")?;
    if !out.status.success() {
        bail!("ffprobe failed for {}: {}", file.display(), String::from_utf8_lossy(&out.stderr));
    }
    serde_json::from_slice(&out.stdout).context("parsing ffprobe output")
}

/// Duration in seconds (container), `None` when ffprobe reports none.
pub fn duration(file: &Path) -> Result<Option<f64>> {
    Ok(probe(file)?["format"]["duration"].as_str().and_then(|s| s.parse().ok()))
}

/// Whether the file has at least one audio stream.
pub fn has_audio(file: &Path) -> Result<bool> {
    Ok(probe(file)?["streams"].as_array().is_some_and(|s| s.iter().any(|x| x["codec_type"] == "audio")))
}

/// Decode any file's audio to 48 kHz stereo (optionally from `start` for `dur` seconds) and return the samples.
pub fn decode_audio(file: &Path, tmp_wav: &Path, start: f64, dur: Option<f64>) -> Result<[Vec<f64>; 2]> {
    let mut args: Vec<String> = vec![];
    if start > 0.0 {
        args.extend(["-ss".into(), format!("{start:.3}")]);
    }
    args.extend(["-i".into(), file.display().to_string()]);
    if let Some(d) = dur {
        args.extend(["-t".into(), format!("{d:.3}")]);
    }
    args.extend(["-vn", "-ac", "2", "-ar", "48000", "-c:a", "pcm_s16le"].map(String::from));
    args.push(tmp_wav.display().to_string());
    ffmpeg(&args, &format!("decoding the audio of {}", file.display()))?;
    let (sr, x) = read_wav(tmp_wav)?;
    let _ = std::fs::remove_file(tmp_wav);
    anyhow::ensure!(sr == 48000, "unexpected sample rate {sr} after decoding {}", file.display());
    Ok(x)
}

/// EBU R128 loudness of an encoded file's own audio (what the viewer hears, AAC overshoot included).
pub fn loudness_of(file: &Path, tmp_wav: &Path) -> Result<Loudness> {
    let x = decode_audio(file, tmp_wav, 0.0, None)?;
    measure(&x, 48000)
}

/// Black stretches `(start, end)` in seconds (`blackdetect`, `min_dur` seconds, pixel threshold `pix_th`).
pub fn black_frames(file: &Path, min_dur: f64, pix_th: f64) -> Result<Vec<(f64, f64)>> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(file)
        .args(["-vf", &format!("blackdetect=d={min_dur}:pix_th={pix_th}"), "-an", "-f", "null", "-"])
        .output()
        .context("running ffmpeg blackdetect")?;
    let log = String::from_utf8_lossy(&out.stderr);
    Ok(parse_black_stretches(&log))
}

/// Parse `blackdetect`'s stderr lines into `(start, end)` stretches.
fn parse_black_stretches(log: &str) -> Vec<(f64, f64)> {
    let num = |l: &str, key: &str| l.split(key).nth(1).and_then(|r| r.split_whitespace().next()).and_then(|v| v.parse::<f64>().ok());
    log.lines().filter(|l| l.contains("black_start")).filter_map(|l| Some((num(l, "black_start:")?, num(l, "black_end:")?))).collect()
}

/// Black stretches and the contact sheet from ONE decode of the file (the two used to each decode the whole video):
/// the video stream is mapped twice, once through `blackdetect` (parsed from stderr), once through the tile sheet.
/// Same filters, same values as the separate [`black_frames`] + [`contact_sheet`] calls, at roughly half the decode
/// cost. (Do not rewrite this as a `split` in one `-filter_complex`: the framesync between the two outputs of a
/// split changes which frames the `fps` filter picks, so the contact sheet comes out different.)
pub fn black_frames_and_contact_sheet(file: &Path, min_dur: f64, pix_th: f64, sheet: &Path, seconds: f64, cols: usize, rows: usize, cell_w: u32) -> Result<Vec<(f64, f64)>> {
    let cells = (cols * rows) as f64;
    let tile_vf = format!("fps={:.5},scale={cell_w}:-2,tile={cols}x{rows}", cells / seconds.max(0.1));
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-y", "-i"])
        .arg(file)
        .args(["-map", "0:v", "-vf", &format!("blackdetect=d={min_dur}:pix_th={pix_th}"), "-an", "-f", "null", "-"])
        .args(["-map", "0:v", "-vf", &tile_vf, "-frames:v", "1", "-update", "1"])
        .arg(sheet)
        .output()
        .context("running ffmpeg blackdetect + contact sheet")?;
    if !out.status.success() {
        bail!("ffmpeg failed for the black frames + contact sheet of {}:\n{}", file.display(), String::from_utf8_lossy(&out.stderr));
    }
    let log = String::from_utf8_lossy(&out.stderr);
    Ok(parse_black_stretches(&log))
}

/// A contact sheet with one row per shot: `cols` frames spread inside each shot, every cell the same size, the rows
/// stacked in order. A sheet of even cells is what someone who did not run the render reads, so a row that belongs to
/// a shot stays a row. With no shots it falls back to the even spread over the whole video.
pub fn contact_sheet_by_shot(file: &Path, out: &Path, shots: &[(f64, f64)], cols: usize, cell_w: u32) -> Result<()> {
    let cols = cols.max(1);
    let dir = out.with_extension("cells");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut rows: Vec<PathBuf> = Vec::new();
    for (i, (t0, t1)) in shots.iter().enumerate() {
        let span = (t1 - t0).max(1e-3);
        let requests: Vec<(f64, PathBuf)> = (0..cols)
            .map(|k| (t0 + span * (k as f64 + 0.5) / cols as f64, dir.join(format!("r{i:02}_c{k:02}.png"))))
            .collect();
        frames_at(file, &requests, cell_w)?;
        let row = dir.join(format!("row{i:02}.png"));
        let mut args: Vec<String> = Vec::new();
        for (_, path) in &requests {
            args.extend(["-i".into(), path.display().to_string()]);
        }
        let inputs: String = (0..cols).map(|k| format!("[{k}:v]")).collect();
        args.extend(["-filter_complex".into(), format!("{inputs}hstack=inputs={cols}"), "-frames:v".into(), "1".into(), "-update".into(), "1".into(), row.display().to_string()]);
        ffmpeg(&args, "a contact-sheet row")?;
        rows.push(row);
    }
    if rows.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
        bail!("no shots to build a contact sheet from");
    }
    if rows.len() == 1 {
        std::fs::copy(&rows[0], out).context("copying the single contact-sheet row")?;
    } else {
        let mut args: Vec<String> = Vec::new();
        for row in &rows {
            args.extend(["-i".into(), row.display().to_string()]);
        }
        let inputs: String = (0..rows.len()).map(|k| format!("[{k}:v]")).collect();
        args.extend(["-filter_complex".into(), format!("{inputs}vstack=inputs={}", rows.len()), "-frames:v".into(), "1".into(), "-update".into(), "1".into(), out.display().to_string()]);
        ffmpeg(&args, "the contact sheet")?;
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// A `cols`×`rows` contact sheet spread evenly over `seconds`, each cell `cell_w` px wide.
pub fn contact_sheet(file: &Path, out: &Path, seconds: f64, cols: usize, rows: usize, cell_w: u32) -> Result<()> {
    let cells = (cols * rows) as f64;
    let vf = format!("fps={:.5},scale={cell_w}:-2,tile={cols}x{rows}", cells / seconds.max(0.1));
    let args: Vec<String> = ["-i".into(), file.display().to_string(), "-vf".into(), vf, "-frames:v".into(), "1".into(), "-update".into(), "1".into(), out.display().to_string()].to_vec();
    ffmpeg(&args, "the contact sheet")
}

/// One frame at `t` seconds, scaled to `width` px (keeps the aspect).
pub fn frame_at(file: &Path, t: f64, out: &Path, width: u32) -> Result<()> {
    let args: Vec<String> =
        ["-ss".into(), format!("{t:.3}"), "-i".into(), file.display().to_string(), "-frames:v".into(), "1".into(), "-update".into(), "1".into(), "-vf".into(), format!("scale={width}:-2"), out.display().to_string()].to_vec();
    ffmpeg(&args, &format!("the frame at {t:.2} s"))
}

/// Several frames from the same file in one ffmpeg process per chunk of four requests. Each request keeps its own
/// `-ss <t> -i FILE` pair (the exact seek of [`frame_at`]) and is mapped to its own output with
/// `-map <input>:v:0 -frames:v 1 -update 1 -vf scale=W:-2 OUT`, selecting the first video stream of each input;
/// the frames match separate [`frame_at`] calls byte-for-byte only for files with a single video stream.
pub fn frames_at(file: &Path, requests: &[(f64, PathBuf)], width: u32) -> Result<()> {
    if requests.is_empty() {
        return Ok(());
    }
    for chunk in requests.chunks(4) {
        let args = frames_at_args(file, chunk, width);
        let times: Vec<String> = chunk.iter().map(|(t, _)| format!("{t:.2}")).collect();
        ffmpeg(&args, &format!("the frames at {} s", times.join(", ")))?;
    }
    Ok(())
}

/// Build the ffmpeg arguments for one batch: one seeked input per request in request order, then one mapped output
/// per request (input `i` → its own file), using the same scale filter as [`frame_at`].
fn frames_at_args(file: &Path, requests: &[(f64, PathBuf)], width: u32) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    for (t, _) in requests {
        args.extend(["-ss".into(), format!("{t:.3}"), "-i".into(), file.display().to_string()]);
    }
    for (i, (_, out)) in requests.iter().enumerate() {
        args.extend([
            "-map".into(),
            format!("{i}:v:0"),
            "-frames:v".into(),
            "1".into(),
            "-update".into(),
            "1".into(),
            "-vf".into(),
            format!("scale={width}:-2"),
            out.display().to_string(),
        ]);
    }
    args
}

/// Per-frame luma motion `(pts_time, ydif)` from ffmpeg `signalstats`, over the window starting at
/// `start` seconds (`dur` caps its length). YDIF is the mean absolute luma difference between sampled
/// frames (about 0 for a frozen frame, tens for fast cuts). Sampling - 15 fps at 160 px wide - keeps the
/// frozen/moving signal intact (a frozen window reads ~0.0005, the calmest real clip ~1.2) while
/// running about 2.4x faster than full-rate full-resolution stats. QA uses it to tell a shot's source
/// apart from a still photo.
pub fn frame_motion(file: &Path, start: f64, dur: Option<f64>) -> Result<Vec<(f64, f64)>> {
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-nostats".into()];
    if start > 0.0 {
        args.extend(["-ss".into(), format!("{start:.3}")]);
    }
    args.extend(["-i".into(), file.display().to_string()]);
    if let Some(d) = dur {
        args.extend(["-t".into(), format!("{d:.3}")]);
    }
    args.extend(["-vf".into(), "fps=15,scale=160:-2,signalstats,metadata=print:file=-".into(), "-an".into(), "-f".into(), "null".into(), "-".into()]);
    let out = Command::new("ffmpeg").args(&args).output().context("running ffmpeg signalstats")?;
    anyhow::ensure!(out.status.success(), "ffmpeg signalstats failed for {}: {}", file.display(), String::from_utf8_lossy(&out.stderr));
    Ok(parse_ydif(&String::from_utf8_lossy(&out.stdout)))
}

/// Picture change over a delivered file, sampled `hz` times a second: `(t, YDIF)` where YDIF is ffmpeg's mean luma
/// difference against the previous sample, 0-255. A frozen picture reads ~0.0002, the calmest frame of a moving
/// clip ~1.2, a cut or a flash in the tens. This reads the render, not a source clip, so it says where the cut the
/// viewer sees stands still.
pub fn pace_profile(file: &Path, hz: f64) -> Result<Vec<(f64, f64)>> {
    let args: Vec<String> = [
        "-hide_banner".into(),
        "-nostats".into(),
        "-i".into(),
        file.display().to_string(),
        "-vf".into(),
        format!("fps={hz:.3},scale=160:-2,signalstats,metadata=print:file=-"),
        "-an".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]
    .to_vec();
    let out = Command::new("ffmpeg").args(&args).output().context("running ffmpeg signalstats over the render")?;
    anyhow::ensure!(out.status.success(), "ffmpeg signalstats failed for {}: {}", file.display(), String::from_utf8_lossy(&out.stderr));
    Ok(parse_ydif(&String::from_utf8_lossy(&out.stdout)))
}

/// Stretches `(start, end)` of the profile whose samples all sit under `threshold` and that last at least `min_dur`
/// seconds. The end is the last still sample, so a 2 s freeze reads as roughly `(start, start + 2)`.
pub fn dead_stretches(profile: &[(f64, f64)], threshold: f64, min_dur: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut run: Option<(f64, f64)> = None;
    for &(t, v) in profile {
        if v < threshold {
            run = Some(match run {
                Some((s, _)) => (s, t),
                None => (t, t),
            });
        } else if let Some((s, e)) = run.take() {
            if e - s >= min_dur {
                out.push((s, e));
            }
        }
    }
    if let Some((s, e)) = run {
        if e - s >= min_dur {
            out.push((s, e));
        }
    }
    out
}

/// Parse `metadata=print` output: a `... pts_time:1.234` line followed by `lavfi.signalstats.YDIF=5.678`.
/// Kept separate from the ffmpeg call so the parsing is unit-testable.
fn parse_ydif(log: &str) -> Vec<(f64, f64)> {
    let mut t = None;
    let mut out = Vec::new();
    for l in log.lines() {
        if let Some(v) = l.split("pts_time:").nth(1) {
            t = v.split_whitespace().next().and_then(|v| v.parse::<f64>().ok());
        } else if let Some(v) = l.split("lavfi.signalstats.YDIF=").nth(1) {
            if let (Some(t), Some(v)) = (t, v.trim().parse::<f64>().ok()) {
                out.push((t, v));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dead_stretches_keeps_runs_that_last() {
        let p = vec![(0.0, 3.0), (0.1, 2.0), (0.2, 0.1), (0.3, 0.2), (0.4, 0.1), (0.5, 0.05), (0.6, 2.5), (0.7, 0.0), (0.8, 0.0)];
        // the 0.2-0.5 s run is long enough at 0.3 s, the 0.7-0.8 s one is not
        assert_eq!(dead_stretches(&p, 0.5, 0.3), vec![(0.2, 0.5)]);
        assert!(dead_stretches(&p, 0.5, 0.5).is_empty());
    }

    #[test]
    fn ydif_parsing_pairs_timestamps_with_values() {
        let log = "frame:0   pts:0       pts_time:0\nlavfi.signalstats.YAVG=12.3\nlavfi.signalstats.YDIF=0\nframe:1   pts:1024    pts_time:0.033333\nlavfi.signalstats.YDIF=6.20553\n";
        assert_eq!(parse_ydif(log), vec![(0.0, 0.0), (0.033333, 6.20553)]);
    }

    #[test]
    fn ydif_parsing_skips_lines_without_ydif() {
        assert_eq!(parse_ydif("frame:0 pts:0 pts_time:0\nlavfi.signalstats.YAVG=1.0\n"), vec![]);
    }

    #[test]
    fn frames_at_args_seeks_each_input_in_order_and_maps_each_output() {
        let file = Path::new("/tmp/in.mp4");
        let requests = vec![(0.3, PathBuf::from("/tmp/cap_00.jpg")), (1.5, PathBuf::from("/tmp/cap_01.jpg"))];
        let args = frames_at_args(file, &requests, 240);
        assert_eq!(
            args,
            [
                "-ss", "0.300", "-i", "/tmp/in.mp4", "-ss", "1.500", "-i", "/tmp/in.mp4", "-map", "0:v:0", "-frames:v", "1", "-update", "1", "-vf", "scale=240:-2", "/tmp/cap_00.jpg", "-map", "1:v:0", "-frames:v", "1", "-update", "1", "-vf", "scale=240:-2", "/tmp/cap_01.jpg",
            ]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>()
        );
    }

    #[test]
    fn frames_at_args_for_no_requests_is_empty() {
        assert!(frames_at_args(Path::new("/tmp/in.mp4"), &[], 240).is_empty());
    }
}
