//! Port of flubber's `order.js`.

use super::math::{distance, polygon_centroid, Ring};

/// Best permutation of `start` onto `end` (identity for 9+ shapes).
pub fn piece_order(start: &[Ring], end: &[Ring]) -> Vec<usize> {
    if start.len() > 8 {
        return (0..start.len()).collect();
    }
    let distances: Vec<Vec<f64>> = start
        .iter()
        .map(|p1| end.iter().map(|p2| squared_distance(p1, p2)).collect())
        .collect();
    best_order(start.len(), &distances)
}

fn best_order(n: usize, distances: &[Vec<f64>]) -> Vec<usize> {
    let mut min = f64::INFINITY;
    let mut best: Vec<usize> = (0..n).collect();
    let start: Vec<usize> = (0..n).collect();
    permute(&start, &mut Vec::new(), 0.0, &mut min, &mut best, distances);
    best
}

fn permute(
    arr: &[usize],
    order: &mut Vec<usize>,
    sum: f64,
    min: &mut f64,
    best: &mut Vec<usize>,
    distances: &[Vec<f64>],
) {
    for i in 0..arr.len() {
        let mut rest = arr.to_vec();
        let cur = rest.remove(i);
        let dist = distances[cur][order.len()];
        if sum + dist < *min {
            if !rest.is_empty() {
                let mut o2 = order.clone();
                o2.push(cur);
                permute(&rest, &mut o2, sum + dist, min, best, distances);
            } else {
                *min = sum + dist;
                let mut o2 = order.clone();
                o2.push(cur);
                *best = o2;
            }
        }
    }
}

fn squared_distance(p1: &Ring, p2: &Ring) -> f64 {
    let d = distance(polygon_centroid(p1), polygon_centroid(p2));
    d * d
}
