//! Port of flubber's `rotate.js`.

use super::math::{distance, Ring};

pub fn rotate(ring: &mut Ring, vs: &Ring) {
    let len = ring.len();
    let mut min = f64::INFINITY;
    let mut best_offset = 0usize;
    for offset in 0..len {
        let mut sum = 0.0;
        for (i, p) in vs.iter().enumerate() {
            let d = distance(ring[(offset + i) % len], *p);
            sum += d * d;
        }
        if sum < min {
            min = sum;
            best_offset = offset;
        }
    }
    if best_offset > 0 {
        ring.rotate_left(best_offset);
    }
}
