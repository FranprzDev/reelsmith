//! Port of flubber's `add.js`.

use super::math::{distance, point_along, polygon_length, Ring};

pub fn add_points(ring: &mut Ring, num_points: usize) {
    if num_points == 0 {
        return;
    }
    let desired_length = ring.len() + num_points;
    let step = polygon_length(ring) / num_points as f64;
    let mut i = 0usize;
    let mut cursor = 0.0;
    let mut insert_at = step / 2.0;
    while ring.len() < desired_length {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        let segment = distance(a, b);
        if insert_at <= cursor + segment {
            let p = if segment != 0.0 { point_along(a, b, (insert_at - cursor) / segment) } else { a };
            ring.insert(i + 1, p);
            insert_at += step;
            continue;
        }
        cursor += segment;
        i += 1;
    }
}

pub fn bisect(ring: &mut Ring, max_segment_length: f64) {
    let mut i = 0usize;
    while i < ring.len() {
        let a = ring[i];
        let mut b = if i == ring.len() - 1 { ring[0] } else { ring[i + 1] };
        while distance(a, b) > max_segment_length {
            b = point_along(a, b, 0.5);
            ring.insert(i + 1, b);
        }
        i += 1;
    }
}
