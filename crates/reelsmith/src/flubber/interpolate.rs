//! Port of flubber's `interpolate.js`.

use super::add::add_points;
use super::math::{interpolate_points_string, Ring};
use super::normalize::normalize_path_string;
use super::rotate::rotate;

/// An interpolator: eased progress t in 0..=1 -> path string.
pub struct Interpolator {
    from: Ring,
    to: Ring,
    from_original: Option<String>,
    to_original: Option<String>,
}

impl Interpolator {
    pub fn at(&self, t: f64) -> String {
        if t < 1e-4 {
            if let Some(o) = &self.from_original {
                return o.clone();
            }
        }
        if 1.0 - t < 1e-4 {
            if let Some(o) = &self.to_original {
                return o.clone();
            }
        }
        interpolate_points_string(&self.from, &self.to, t)
    }
}

/// flubber.interpolate(fromShape, toShape, { maxSegmentLength }) with string output.
pub fn interpolate(from: &str, to: &str, max_segment_length: f64) -> Result<Interpolator, String> {
    let mut from_ring = normalize_path_string(from, max_segment_length)?;
    let mut to_ring = normalize_path_string(to, max_segment_length)?;
    Ok(interpolate_ring(
        std::mem::take(&mut from_ring),
        std::mem::take(&mut to_ring),
        Some(from.to_string()),
        Some(to.to_string()),
    ))
}

/// interpolateRing: equalize point counts, rotate for best offset, lerp.
pub fn interpolate_ring(mut from: Ring, mut to: Ring, from_o: Option<String>, to_o: Option<String>) -> Interpolator {
    let diff = from.len() as isize - to.len() as isize;
    if diff < 0 {
        add_points(&mut from, (-diff) as usize);
    } else if diff > 0 {
        add_points(&mut to, diff as usize);
    }
    rotate(&mut from, &to);
    Interpolator { from, to, from_original: from_o, to_original: to_o }
}
