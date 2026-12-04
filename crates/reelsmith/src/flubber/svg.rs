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
