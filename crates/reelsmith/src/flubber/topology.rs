// Rust port of flubber's topology.js + the topojson-client subset it uses
// (neighbors, mergeArcs, feature/object, stitch) and d3-array bisector.
// Faithful to JS semantics: iteration orders, insertion-ordered string-key
// maps, stable sorts, and ~i arc negation.

use super::svg::js_num;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug)]
pub struct Geometry {
    pub area: f64,
    pub arcs: Vec<Vec<i32>>, // Polygon: list of rings, each a list of signed arc indexes
}

pub struct Topology {
    pub arcs: Vec<Vec<[f64; 2]>>,
    pub geometries: Vec<Geometry>,
}

// d3-polygon polygonArea: closing-edge-first summation, area / 2
fn polygon_area(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    let mut a = ring[n - 1];
    let mut area = 0.0;
    for i in 0..n {
        let b = ring[i];
        area += a[0] * b[1] - a[1] * b[0];
        a = b;
    }
    area / 2.0
}

pub fn create_topology(triangles: &[[[usize; 2]; 3]], ring: &[[f64; 2]]) -> Topology {
    let mut arc_indices: HashMap<(usize, usize), usize> = HashMap::new();
    let mut topology = Topology { arcs: Vec::new(), geometries: Vec::new() };

    for triangle in triangles {
        let mut geometry: Vec<i32> = Vec::with_capacity(3);
        for arc in triangle {
            let slug = if arc[0] < arc[1] { (arc[0], arc[1]) } else { (arc[1], arc[0]) };
            let coordinates = vec![ring[arc[0]], ring[arc[1]]];
            if let Some(&idx) = arc_indices.get(&slug) {
                geometry.push(!(idx as i32)); // ~idx
            } else {
                let idx = topology.arcs.len();
                arc_indices.insert(slug, idx);
                geometry.push(idx as i32);
                topology.arcs.push(coordinates);
            }
        }
        let tri_ring = [ring[triangle[0][0]], ring[triangle[1][0]], ring[triangle[2][0]]];
        let area = polygon_area(&tri_ring).abs();
        topology.geometries.push(Geometry { area, arcs: vec![geometry] });
    }

    // stable sort smallest first, comparator (a,b) => a.area - b.area
    topology.geometries.sort_by(|a, b| a.area.partial_cmp(&b.area).unwrap_or(std::cmp::Ordering::Equal));
    topology
}

pub fn collapse_topology(topology: Topology, num_pieces: usize) -> Result<Vec<Vec<[f64; 2]>>, String> {
    let Topology { arcs, mut geometries } = topology;
    let topology = Topology { arcs, geometries: Vec::new() };

    while geometries.len() > num_pieces {
        merge_smallest_feature(&topology, &mut geometries);
    }

    if num_pieces > geometries.len() {
        return Err(format!("Can't collapse topology into {} pieces.", num_pieces));
    }

    let mut out = Vec::with_capacity(geometries.len());
    for g in &geometries {
        let coords = object_polygon(&topology, &g.arcs);
        let mut ring0 = coords.into_iter().next().unwrap_or_default();
        ring0.pop();
        out.push(ring0);
    }
    Ok(out)
}

fn merge_smallest_feature(topology: &Topology, geometries: &mut Vec<Geometry>) {
    let smallest = geometries[0].clone();
    let nbrs = neighbors(geometries);
    let neighbor_index = nbrs[0][0];
    let neighbor = geometries[neighbor_index].clone();

    let merged = merge_arcs(topology, &[smallest.clone(), neighbor.clone()]);
    let merged_area = smallest.area + neighbor.area;
    // MultiPolygon -> Polygon
    let merged_arcs: Vec<Vec<i32>> = merged.into_iter().next().unwrap_or_default();

    // Delete smallest and its chosen neighbor (neighborIndex > 0 always)
    geometries.remove(neighbor_index);
    geometries.remove(0);

    // bisector(d => d.area).left
    let mut lo = 0usize;
    let mut hi = geometries.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if geometries[mid].area < merged_area {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    geometries.insert(lo, Geometry { area: merged_area, arcs: merged_arcs });
}

// topojson-client neighbors.js. indexesByArc is a JS object with integer keys,
// which iterate in ascending numeric order: BTreeMap.
fn neighbors(objects: &[Geometry]) -> Vec<Vec<usize>> {
    let mut indexes_by_arc: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    let mut neighbors: Vec<Vec<usize>> = objects.iter().map(|_| Vec::new()).collect();

    for (i, o) in objects.iter().enumerate() {
        for ring in &o.arcs {
            for &a in ring {
                let k = if a < 0 { !a } else { a };
                indexes_by_arc.entry(k).or_default().push(i);
            }
        }
    }

    for (_arc, indexes) in &indexes_by_arc {
        let m = indexes.len();
        for j in 0..m {
            for k in (j + 1)..m {
                let ij = indexes[j];
                let ik = indexes[k];
                insert_unique_sorted(&mut neighbors[ij], ik);
                insert_unique_sorted(&mut neighbors[ik], ij);
            }
        }
    }
    neighbors
}

// topojson-client bisect.js (bisectLeft) + splice insert when absent
fn insert_unique_sorted(n: &mut Vec<usize>, x: usize) {
    let mut lo = 0usize;
    let mut hi = n.len();
    while lo < hi {
        let mid = (lo + hi) >> 1;
        if n[mid] < x {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if n.get(lo) != Some(&x) {
        n.insert(lo, x);
    }
}

// topojson-client merge.js planarRingArea (doubled area, abs)
fn planar_ring_area(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    let mut a = ring[n - 1];
    let mut area = 0.0;
    for i in 0..n {
        let b = ring[i];
        area += a[0] * b[1] - a[1] * b[0];
        a = b;
    }
    area.abs()
}

// feature.js object() for a Polygon geometry: arcs (list of rings) -> rings of points
fn object_polygon(topology: &Topology, arcs: &[Vec<i32>]) -> Vec<Vec<[f64; 2]>> {
    fn line(topology: &Topology, arcs: &[i32]) -> Vec<[f64; 2]> {
        let mut points: Vec<[f64; 2]> = Vec::new();
        for &i in arcs {
            if !points.is_empty() {
                points.pop();
            }
            let a = &topology.arcs[if i < 0 { !i as usize } else { i as usize }];
            let start = points.len();
            for p in a {
                points.push(*p);
            }
            if i < 0 {
                points[start..].reverse();
            }
        }
        if points.len() < 2 {
            points.push(points[0]);
        }
        points
    }
    arcs.iter()
        .map(|ring_arcs| {
            let mut points = line(topology, ring_arcs);
            while points.len() < 4 {
                points.push(points[0]);
            }
            points
        })
        .collect()
}

// topojson-client merge.js mergeArcs; objects are Polygon geometries here.
// Returns MultiPolygon arcs: groups -> rings -> signed arc indexes.
fn merge_arcs(topology: &Topology, objects: &[Geometry]) -> Vec<Vec<Vec<i32>>> {
    // polygons: each object's arcs (list of rings) is one "polygon"
    let mut polygons: Vec<&Vec<Vec<i32>>> = Vec::new();
    let mut polygons_by_arc: HashMap<i32, Vec<usize>> = HashMap::new();

    for o in objects {
        let poly_idx = polygons.len();
        for ring in o.arcs.iter() {
            for &arc in ring {
                let k = if arc < 0 { !arc } else { arc };
                polygons_by_arc.entry(k).or_default().push(poly_idx);
            }
        }
        polygons.push(&o.arcs);
    }

    // Group connected polygons (DFS with a LIFO stack, `._` flags)
    let mut flags = vec![false; polygons.len()];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for p0 in 0..polygons.len() {
        if !flags[p0] {
            let mut group = Vec::new();
            let mut stack = vec![p0];
            flags[p0] = true;
            groups.push(Vec::new());
            while let Some(pi) = stack.pop() {
                group.push(pi);
                for ring in polygons[pi].iter() {
                    for &arc in ring {
                        let k = if arc < 0 { !arc } else { arc };
                        for &pj in &polygons_by_arc[&k] {
                            if !flags[pj] {
                                flags[pj] = true;
                                stack.push(pj);
                            }
                        }
                    }
                }
            }
            let last = groups.last_mut().unwrap();
            *last = group;
        }
    }

    let mut out: Vec<Vec<Vec<i32>>> = Vec::new();
    for group in &groups {
        let mut arcs: Vec<i32> = Vec::new();
        for &pi in group {
            for ring in polygons[pi].iter() {
                for &arc in ring {
                    let k = if arc < 0 { !arc } else { arc };
                    if polygons_by_arc[&k].len() < 2 {
                        arcs.push(arc);
                    }
                }
            }
        }

        let mut stitched = stitch(topology, arcs);

        // choose exterior ring: greatest absolute area
        let n = stitched.len();
        if n > 1 {
            let mut k = planar_ring_area(&object_polygon(topology, &[stitched[0].clone()])[0]);
            for i in 1..n {
                let ki = planar_ring_area(&object_polygon(topology, &[stitched[i].clone()])[0]);
                if ki > k {
                    stitched.swap(0, i);
                    k = ki;
                }
            }
        }

        if !stitched.is_empty() {
            out.push(stitched);
        }
    }
    out
}

// JS object-key string for a point: String([x, y])
fn point_key(p: [f64; 2]) -> String {
    let mut s = js_num(p[0]);
    s.push(',');
    s.push_str(&js_num(p[1]));
    s
}

// Insertion-ordered string map over fragment arena indexes (JS object with
// non-integer keys iterates in insertion order).
struct OrderedMap {
    entries: Vec<(String, usize)>,
}

impl OrderedMap {
    fn new() -> Self {
        OrderedMap { entries: Vec::new() }
    }
    fn get(&self, k: &str) -> Option<usize> {
        self.entries.iter().find(|(key, _)| key == k).map(|(_, v)| *v)
    }
    fn insert(&mut self, k: String, v: usize) {
        if let Some(e) = self.entries.iter_mut().find(|(key, _)| *key == k) {
            e.1 = v;
        } else {
            self.entries.push((k, v));
        }
    }
    fn remove_key(&mut self, k: &str) {
        self.entries.retain(|(key, _)| key != k);
    }
}

struct Frag {
    items: Vec<i32>,
    start: String,
    end: String,
}

// topojson-client stitch.js (no transform)
fn stitch(topology: &Topology, mut arcs: Vec<i32>) -> Vec<Vec<i32>> {
    // Stitch empty arcs first. JS forEach reads live array values.
    let mut empty_index: isize = -1;
    for j in 0..arcs.len() {
        let i = arcs[j];
        let arc = &topology.arcs[if i < 0 { !i as usize } else { i as usize }];
        let falsy = |v: f64| v == 0.0 || v.is_nan();
        if arc.len() < 3 && falsy(arc[1][0]) && falsy(arc[1][1]) {
            empty_index += 1;
            arcs.swap(empty_index as usize, j);
        }
    }

    let ends = |i: i32| -> (String, String) {
        let arc = &topology.arcs[if i < 0 { !i as usize } else { i as usize }];
        let p0 = arc[0];
        let p1 = arc[arc.len() - 1];
        if i < 0 {
            (point_key(p1), point_key(p0))
        } else {
            (point_key(p0), point_key(p1))
        }
    };

    let mut frags: Vec<Frag> = Vec::new();
    let mut by_start = OrderedMap::new();
    let mut by_end = OrderedMap::new();

    for idx in 0..arcs.len() {
        let i = arcs[idx];
        let (start, end) = ends(i);

        if let Some(fi) = by_end.get(&start) {
            let old_end = frags[fi].end.clone();
            by_end.remove_key(&old_end);
            frags[fi].items.push(i);
            frags[fi].end = end.clone();
            if let Some(gi) = by_start.get(&end) {
                let old_g_start = frags[gi].start.clone();
                by_start.remove_key(&old_g_start);
                let fg = if gi == fi {
                    fi
                } else {
                    let mut items = frags[fi].items.clone();
                    items.extend(frags[gi].items.iter().copied());
                    frags.push(Frag { items, start: String::new(), end: String::new() });
                    frags.len() - 1
                };
                let f_start = frags[fi].start.clone();
                let g_end = frags[gi].end.clone();
                frags[fg].start = f_start.clone();
                frags[fg].end = g_end.clone();
                by_start.insert(f_start, fg);
                by_end.insert(g_end, fg);
            } else {
                let f_start = frags[fi].start.clone();
                let f_end = frags[fi].end.clone();
                by_start.insert(f_start, fi);
                by_end.insert(f_end, fi);
            }
        } else if let Some(fi) = by_start.get(&end) {
            let old_start = frags[fi].start.clone();
            by_start.remove_key(&old_start);
            frags[fi].items.insert(0, i);
            frags[fi].start = start.clone();
            if let Some(gi) = by_end.get(&start) {
                let old_g_end = frags[gi].end.clone();
                by_end.remove_key(&old_g_end);
                let gf = if gi == fi {
                    fi
                } else {
                    let mut items = frags[gi].items.clone();
                    items.extend(frags[fi].items.iter().copied());
                    frags.push(Frag { items, start: String::new(), end: String::new() });
                    frags.len() - 1
                };
                let g_start = frags[gi].start.clone();
                let f_end = frags[fi].end.clone();
                frags[gf].start = g_start.clone();
                frags[gf].end = f_end.clone();
                by_start.insert(g_start, gf);
                by_end.insert(f_end, gf);
            } else {
                let f_start = frags[fi].start.clone();
                let f_end = frags[fi].end.clone();
                by_start.insert(f_start, fi);
                by_end.insert(f_end, fi);
            }
        } else {
            frags.push(Frag { items: vec![i], start: start.clone(), end: end.clone() });
            let fi = frags.len() - 1;
            by_start.insert(start, fi);
            by_end.insert(end, fi);
        }
    }

    let mut fragments: Vec<Vec<i32>> = Vec::new();
    let mut stitched: HashMap<i32, bool> = HashMap::new();

    // JS: flush(fragmentByEnd, fragmentByStart) then flush(fragmentByStart, fragmentByEnd).
    // flush iterates the first map in insertion order and deletes f.start from the second.
    {
        let entries: Vec<(String, usize)> = by_end.entries.clone();
        for (_k, fi) in entries {
            by_start.remove_key(&frags[fi].start.clone());
            for &i in &frags[fi].items {
                stitched.insert(if i < 0 { !i } else { i }, true);
            }
            fragments.push(frags[fi].items.clone());
        }
        let entries: Vec<(String, usize)> = by_start.entries.clone();
        for (_k, fi) in entries {
            by_end.remove_key(&frags[fi].start.clone());
            for &i in &frags[fi].items {
                stitched.insert(if i < 0 { !i } else { i }, true);
            }
            fragments.push(frags[fi].items.clone());
        }
    }

    for &i in &arcs {
        let k = if i < 0 { !i } else { i };
        if !stitched.contains_key(&k) {
            fragments.push(vec![i]);
        }
    }

    fragments
}
