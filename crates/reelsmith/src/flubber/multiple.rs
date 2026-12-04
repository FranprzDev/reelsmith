//! Port of flubber's `multiple.js`: separate/combine with string output (non-single).

use super::add::add_points;
use super::interpolate::{interpolate_ring, Interpolator};
use super::math::Ring;
use super::normalize::normalize_path_string;
use super::order::piece_order;
use super::triangulate::triangulate;

/// One piece of a separate/combine morph: eased progress t in 0..=1 -> path string.
pub struct PieceInterpolator {
    inner: Interpolator,
    reversed: bool,
}

impl PieceInterpolator {
    /// Wrap a plain pairs interpolator (flubber.interpolate) as a piece.
    pub fn new(inner: Interpolator) -> Self {
        PieceInterpolator { inner, reversed: false }
    }

    pub fn at(&self, t: f64) -> String {
        if self.reversed {
            self.inner.at(1.0 - t)
        } else {
            self.inner.at(t)
        }
    }
}

/// flubber.separate(fromShape, toShapes, { maxSegmentLength, string: true })
pub fn separate(
    from: &str,
    to_shapes: &[String],
    max_segment_length: f64,
) -> Result<Vec<PieceInterpolator>, String> {
    let mut from_ring = normalize_path_string(from, max_segment_length)?;
    let deficit = (to_shapes.len() + 2).saturating_sub(from_ring.len());
    if deficit > 0 {
        add_points(&mut from_ring, deficit);
    }
    let from_rings = triangulate(&from_ring, to_shapes.len())?;
    let mut to_rings: Vec<Ring> = Vec::with_capacity(to_shapes.len());
    for s in to_shapes {
        to_rings.push(normalize_path_string(s, max_segment_length)?);
    }

    let order = piece_order(&from_rings, &to_rings);
    let mut out = Vec::with_capacity(order.len());
    for (i, &d) in order.iter().enumerate() {
        let inner = interpolate_ring(
            from_rings[d].clone(),
            std::mem::take(&mut to_rings[i]),
            None,
            Some(to_shapes[i].clone()),
        );
        out.push(PieceInterpolator { inner, reversed: false });
    }
    Ok(out)
}

/// flubber.combine(fromShapes, toShape, { maxSegmentLength, string: true })
pub fn combine(
    from_shapes: &[String],
    to: &str,
    max_segment_length: f64,
) -> Result<Vec<PieceInterpolator>, String> {
    let mut pieces = separate(to, from_shapes, max_segment_length)?;
    for p in &mut pieces {
        p.reversed = true;
    }
    Ok(pieces)
}
