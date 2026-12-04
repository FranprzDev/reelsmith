//! Port of flubber's `svg.js` output side; parsing lives in `svgpath.rs`/`pathprops.rs`.

use super::math::Ring;

/// flubber toPathString: "M" + points joined by "L" + "Z", numbers as JS prints them.
pub fn to_path_string(ring: &Ring) -> String {
    let mut out = String::with_capacity(ring.len() * 16);
    for (i, p) in ring.iter().enumerate() {
        out.push(if i == 0 { 'M' } else { 'L' });
        out.push_str(&js_num(p[0]));
        out.push(',');
        out.push_str(&js_num(p[1]));
    }
    out.push('Z');
    out
}

/// JavaScript Number→String for the coordinate ranges morphs produce (|v| < 1e21, |v| >= 1e-6).
/// Rust's Display already prints the shortest round-trip decimal without exponent there.
pub fn js_num(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string(); // JS prints -0 as "0" in Array.join
    }
    if v.abs() >= 1e21 || v.abs() < 1e-6 {
        // exponent notation: extremely unlikely for morph coordinates; keep it exact anyway
        return js_exponent(v);
    }
    format!("{v}")
}

fn js_exponent(v: f64) -> String {
    // Match JS e.g. 1e-7 -> "1e-7", 1.5e21 -> "1.5e+21"
    let s = format!("{v:e}"); // e.g. "1.5e21"
    let (mant, exp) = s.split_once('e').unwrap();
    let mant = mant.trim_end_matches('0').trim_end_matches('.');
    let exp: i64 = exp.parse().unwrap();
    let sign = if exp >= 0 { "+" } else { "" };
    format!("{mant}e{sign}{exp}")
}

use super::pathprops;
use super::svgpath;

pub struct ConvertedRing {
    pub ring: Ring,
    pub skip_bisect: bool,
}

/// flubber svg.js split(): abs().toString().split("M") with trim/re-prefix.
pub fn split_path_string(s: &str) -> Result<Vec<String>, String> {
    let mut parsed = svgpath::path_parse(s)?;
    svgpath::abs(&mut parsed);
    let s = svgpath::to_string(&parsed);
    Ok(s
        .split('M')
        .enumerate()
        .filter_map(|(i, d)| {
            let d = d.trim();
            if d.is_empty() {
                None
            } else if i > 0 {
                Some(format!("M{d}"))
            } else {
                Some(d.to_string())
            }
        })
        .collect())
}

/// flubber svg.js pathStringToRing: exact ring for M/L/H/V-only paths, else
/// length-sampled ring via svg-path-properties.
pub fn path_string_to_ring(s: &str, max_segment_length: f64) -> Result<ConvertedRing, String> {
    let mut parsed = svgpath::path_parse(s)?;
    svgpath::abs(&mut parsed);

    if let Some(ring) = exact_ring(&parsed) {
        return Ok(ConvertedRing { ring, skip_bisect: false });
    }
    approximate_ring(&parsed, max_segment_length)
}

fn exact_ring(parsed: &[svgpath::Seg]) -> Option<Ring> {
    let mut ring: Ring = Vec::new();
    if parsed.is_empty() || parsed[0].cmd != 'M' {
        return None;
    }
    for (i, seg) in parsed.iter().enumerate() {
        match seg.cmd {
            'M' if i > 0 => break,
            'Z' => break,
            'M' | 'L' => ring.push([seg.params[0], seg.params[1]]),
            'H' => {
                let y = ring.last()?[1];
                ring.push([seg.params[0], y]);
            }
            'V' => {
                let x = ring.last()?[0];
                ring.push([x, seg.params[0]]);
            }
            _ => return None,
        }
    }
    if ring.is_empty() { None } else { Some(ring) }
}

fn approximate_ring(parsed: &[svgpath::Seg], max_segment_length: f64) -> Result<ConvertedRing, String> {
    let s = svgpath::to_string(parsed);
    let first = s
        .split('M')
        .enumerate()
        .filter_map(|(i, d)| {
            let d = d.trim();
            if d.is_empty() {
                None
            } else if i > 0 {
                Some(format!("M{d}"))
            } else {
                Some(d.to_string())
            }
        })
        .next()
        .ok_or_else(|| super::normalize::INVALID_INPUT.to_string())?;

    let m = pathprops::new(&first);
    let len = m.get_total_length();
    let mut num_points = 3usize;
    if max_segment_length.is_finite() && max_segment_length > 0.0 {
        num_points = num_points.max((len / max_segment_length).ceil() as usize);
    }
    let mut ring: Ring = Vec::with_capacity(num_points);
    for i in 0..num_points {
        let p = m.get_point_at_length(len * i as f64 / num_points as f64);
        ring.push([p.0, p.1]);
    }
    Ok(ConvertedRing { ring, skip_bisect: true })
}
