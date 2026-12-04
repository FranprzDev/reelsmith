//! Pure-Rust port of flubber's `math.js` and the d3-polygon helpers it uses
//! (flubber 0.4.2, MIT (c) 2017 Noah Veltman; d3-polygon, BSD-3 (c) Mike Bostock).

pub type Point = [f64; 2];
pub type Ring = Vec<Point>;

pub fn distance(a: Point, b: Point) -> f64 {
    ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])).sqrt()
}

pub fn point_along(a: Point, b: Point, pct: f64) -> Point {
    [a[0] + (b[0] - a[0]) * pct, a[1] + (b[1] - a[1]) * pct]
}

pub fn same_point(a: Point, b: Point) -> bool {
    distance(a, b) < 1e-9
}

/// d3-polygon polygonArea: signed area, counterclockwise polygons are positive... d3 returns
/// negative for clockwise (screen coords); kept exactly as d3 computes it.
pub fn polygon_area(ring: &[Point]) -> f64 {
    let mut sum = 0.0;
    let n = ring.len();
    if n < 3 {
        // d3 iterates regardless; with <3 points the sum is 0 for our inputs
    }
    let mut i = 0usize;
    while i < n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        sum += a[0] * b[1] - b[0] * a[1];
        i += 1;
    }
    // d3-polygon: sum is computed over edges (last point to first included) then /2, negated
    -sum / 2.0
}

/// d3-polygon polygonLength: perimeter of the closed ring.
pub fn polygon_length(ring: &[Point]) -> f64 {
    let n = ring.len();
    if n < 2 {
        return 0.0;
    }
    // d3-polygon polygonLength: starts from the closing edge (last -> first),
    // then edges 0->1, 1->2, ... in that order (summation order matters for parity).
    let mut sum = 0.0;
    let mut a = ring[n - 1];
    for i in 0..n {
        let b = ring[i];
        let xa = a[0] - b[0];
        let ya = a[1] - b[1];
        sum += (xa * xa + ya * ya).sqrt();
        a = b;
    }
    sum
}

fn non_zero_area(ring: &[Point]) -> bool {
    for i in 0..ring.len().saturating_sub(2) {
        let a = ring[i];
        let b = ring[i + 1];
        let c = ring[i + 2];
        if a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]) != 0.0 {
            return true;
        }
    }
    false
}

/// flubber's polygonCentroid: d3 centroid, or plain midpoint of the ends for degenerate rings.
pub fn polygon_centroid(ring: &[Point]) -> Point {
    if non_zero_area(ring) {
        d3_centroid(ring)
    } else {
        [
            (ring[0][0] + ring[ring.len() - 1][0]) / 2.0,
            (ring[0][1] + ring[ring.len() - 1][1]) / 2.0,
        ]
    }
}

/// d3-polygon centroid (area-weighted).
fn d3_centroid(ring: &[Point]) -> Point {
    let n = ring.len();
    let mut x = 0.0;
    let mut y = 0.0;
    let mut a = 0.0;
    let mut last = ring[n - 1];
    for i in 0..n {
        let cur = ring[i];
        let k = last[0] * cur[1] - cur[0] * last[1];
        a += k;
        x += (last[0] + cur[0]) * k;
        y += (last[1] + cur[1]) * k;
        last = cur;
    }
    a *= 3.0;
    if a == 0.0 {
        return [(ring[0][0] + ring[n - 1][0]) / 2.0, (ring[0][1] + ring[n - 1][1]) / 2.0];
    }
    [x / a, y / a]
}

/// flubber interpolatePoints(string=true): lerp every point, then toPathString.
pub fn interpolate_points_string(a: &Ring, b: &Ring, t: f64) -> String {
    let mut ring = Vec::with_capacity(a.len());
    for (pa, pb) in a.iter().zip(b.iter()) {
        ring.push([pa[0] + t * (pb[0] - pa[0]), pa[1] + t * (pb[1] - pa[1])]);
    }
    crate::flubber::svg::to_path_string(&ring)
}
