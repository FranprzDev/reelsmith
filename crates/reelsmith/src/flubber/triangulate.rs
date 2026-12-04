// Rust port of flubber's triangulate.js

use super::earcut::earcut;
use super::topology::{collapse_topology, create_topology};

pub fn triangulate(ring: &[[f64; 2]], num_pieces: usize) -> Result<Vec<Vec<[f64; 2]>>, String> {
    collapse_topology(create_topology(&cut(ring), ring), num_pieces)
}

pub fn cut(ring: &[[f64; 2]]) -> Vec<[[usize; 2]; 3]> {
    let mut coords: Vec<f64> = Vec::with_capacity(ring.len() * 2);
    for p in ring {
        coords.push(p[0]);
        coords.push(p[1]);
    }
    let cuts = earcut(&coords);
    let mut triangles = Vec::with_capacity(cuts.len() / 3);
    for i in (0..cuts.len()).step_by(3) {
        triangles.push([[cuts[i], cuts[i + 1]], [cuts[i + 1], cuts[i + 2]], [cuts[i + 2], cuts[i]]]);
    }
    triangles
}

