//! Port of flubber's `normalize.js`.

use super::add::bisect;
use super::math::{polygon_area, same_point, Ring};
use super::svg::path_string_to_ring;

pub const INVALID_INPUT: &str = "All shapes must be supplied as arrays of [x, y] points or an SVG path string";

/// normalizeRing from a path string: parse, drop a duplicated closing point, force clockwise,
/// bisect long segments (unless the ring was already sampled by length).
pub fn normalize_path_string(d: &str, max_segment_length: f64) -> Result<Ring, String> {
    let converted = path_string_to_ring(d, max_segment_length)?;
    let mut points = converted.ring;
    if !valid_ring(&points) {
        return Err(INVALID_INPUT.into());
    }
    if points.len() > 1 && same_point(points[0], points[points.len() - 1]) {
        points.pop();
    }
    if polygon_area(&points) > 0.0 {
        points.reverse();
    }
    if !converted.skip_bisect && max_segment_length.is_finite() && max_segment_length > 0.0 {
        bisect(&mut points, max_segment_length);
    }
    Ok(points)
}

fn valid_ring(ring: &Ring) -> bool {
    ring.iter().all(|p| p[0].is_finite() && p[1].is_finite())
}
