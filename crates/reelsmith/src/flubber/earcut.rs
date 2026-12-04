//! Port of earcut 2.x (ISC, Mapbox) triangulation, reduced to the no-holes path
//! flubber uses. Arena indices replace the JS linked-list pointers; logic and
//! arithmetic order follow the original exactly.

#[derive(Clone)]
struct Node {
    i: usize, // vertex index * dim in coords array (as in JS: raw index)
    x: f64,
    y: f64,
    prev: usize,
    next: usize,
    z: i64,
    prev_z: Option<usize>,
    next_z: Option<usize>,
    steiner: bool,
}

pub struct Earcut {
    nodes: Vec<Node>,
}

const DIM: usize = 2;

impl Earcut {
    fn new_node(&mut self, i: usize, x: f64, y: f64) -> usize {
        self.nodes.push(Node {
            i,
            x,
            y,
            prev: usize::MAX,
            next: usize::MAX,
            z: 0,
            prev_z: None,
            next_z: None,
            steiner: false,
        });
        self.nodes.len() - 1
    }

    fn insert_node(&mut self, i: usize, x: f64, y: f64, last: Option<usize>) -> usize {
        let p = self.new_node(i, x, y);
        match last {
            None => {
                self.nodes[p].prev = p;
                self.nodes[p].next = p;
            }
            Some(last) => {
                let ln = self.nodes[last].next;
                self.nodes[p].next = ln;
                self.nodes[p].prev = last;
                self.nodes[ln].prev = p;
                self.nodes[last].next = p;
            }
        }
        p
    }

    fn remove_node(&mut self, p: usize) {
        let (pp, pn) = (self.nodes[p].prev, self.nodes[p].next);
        self.nodes[pn].prev = pp;
        self.nodes[pp].next = pn;
        if let Some(pz) = self.nodes[p].prev_z {
            self.nodes[pz].next_z = self.nodes[p].next_z;
        }
        if let Some(nz) = self.nodes[p].next_z {
            self.nodes[nz].prev_z = self.nodes[p].prev_z;
        }
    }

    fn signed_area(data: &[f64], start: usize, end: usize) -> f64 {
        let mut sum = 0.0;
        let mut j = end - DIM;
        let mut i = start;
        while i < end {
            sum += (data[j] - data[i]) * (data[i + 1] + data[j + 1]);
            j = i;
            i += DIM;
        }
        sum
    }

    fn linked_list(&mut self, data: &[f64], start: usize, end: usize, clockwise: bool) -> Option<usize> {
        let mut last = None;
        if clockwise == (Self::signed_area(data, start, end) > 0.0) {
            let mut i = start;
            while i < end {
                last = Some(self.insert_node(i, data[i], data[i + 1], last));
                i += DIM;
            }
        } else {
            let mut i = end as isize - DIM as isize;
            while i >= start as isize {
                let iu = i as usize;
                last = Some(self.insert_node(iu, data[iu], data[iu + 1], last));
                i -= DIM as isize;
            }
        }
        if let Some(l) = last {
            if self.equals(l, self.nodes[l].next) {
                self.remove_node(l);
                last = Some(self.nodes[l].next);
            }
        }
        last
    }

    fn equals(&self, p1: usize, p2: usize) -> bool {
        self.nodes[p1].x == self.nodes[p2].x && self.nodes[p1].y == self.nodes[p2].y
    }

    fn area(&self, p: usize, q: usize, r: usize) -> f64 {
        let (p, q, r) = (&self.nodes[p], &self.nodes[q], &self.nodes[r]);
        (q.y - p.y) * (r.x - q.x) - (q.x - p.x) * (r.y - q.y)
    }

    fn filter_points(&mut self, start: Option<usize>, end: Option<usize>) -> Option<usize> {
        let mut start = start?;
        let mut end = end.unwrap_or(start);
        let mut p = start;
        loop {
            let mut again = false;
            let (pp, pn) = (self.nodes[p].prev, self.nodes[p].next);
            if !self.nodes[p].steiner && (self.equals(p, pn) || self.area(pp, p, pn) == 0.0) {
                self.remove_node(p);
                p = self.nodes[p].prev;
                end = p;
                if p == self.nodes[p].next {
                    break;
                }
                again = true;
            } else {
                p = self.nodes[p].next;
            }
            if !(again || p != end) {
                break;
            }
        }
        let _ = start;
        start = end;
        Some(start)
    }
}

fn point_in_triangle(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64, px: f64, py: f64) -> bool {
    (cx - px) * (ay - py) >= (ax - px) * (cy - py)
        && (ax - px) * (by - py) >= (bx - px) * (ay - py)
        && (bx - px) * (cy - py) >= (cx - px) * (by - py)
}

fn z_order(x: f64, y: f64, min_x: f64, min_y: f64, inv_size: f64) -> i64 {
    let mut x = ((x - min_x) * inv_size) as i32;
    let mut y = ((y - min_y) * inv_size) as i32;
    x = (x | (x << 8)) & 0x00FF00FF;
    x = (x | (x << 4)) & 0x0F0F0F0F;
    x = (x | (x << 2)) & 0x33333333;
    x = (x | (x << 1)) & 0x55555555;
    y = (y | (y << 8)) & 0x00FF00FF;
    y = (y | (y << 4)) & 0x0F0F0F0F;
    y = (y | (y << 2)) & 0x33333333;
    y = (y | (y << 1)) & 0x55555555;
    (x | (y << 1)) as i64
}

impl Earcut {
    fn is_ear(&self, ear: usize) -> bool {
        let a = self.nodes[ear].prev;
        let b = ear;
        let c = self.nodes[ear].next;
        if self.area(a, b, c) >= 0.0 {
            return false;
        }
        let (ax, ay) = (self.nodes[a].x, self.nodes[a].y);
        let (bx, by) = (self.nodes[b].x, self.nodes[b].y);
        let (cx, cy) = (self.nodes[c].x, self.nodes[c].y);
        let x0 = if ax < bx { if ax < cx { ax } else { cx } } else { if bx < cx { bx } else { cx } };
        let y0 = if ay < by { if ay < cy { ay } else { cy } } else { if by < cy { by } else { cy } };
        let x1 = if ax > bx { if ax > cx { ax } else { cx } } else { if bx > cx { bx } else { cx } };
        let y1 = if ay > by { if ay > cy { ay } else { cy } } else { if by > cy { by } else { cy } };
        let mut p = self.nodes[c].next;
        while p != a {
            let (px, py) = (self.nodes[p].x, self.nodes[p].y);
            if px >= x0
                && px <= x1
                && py >= y0
                && py <= y1
                && point_in_triangle(ax, ay, bx, by, cx, cy, px, py)
                && self.area(self.nodes[p].prev, p, self.nodes[p].next) >= 0.0
            {
                return false;
            }
            p = self.nodes[p].next;
        }
        true
    }

    fn is_ear_hashed(&self, ear: usize, min_x: f64, min_y: f64, inv_size: f64) -> bool {
        let a = self.nodes[ear].prev;
        let b = ear;
        let c = self.nodes[ear].next;
        if self.area(a, b, c) >= 0.0 {
            return false;
        }
        let (ax, ay) = (self.nodes[a].x, self.nodes[a].y);
        let (bx, by) = (self.nodes[b].x, self.nodes[b].y);
        let (cx, cy) = (self.nodes[c].x, self.nodes[c].y);
        let x0 = if ax < bx { if ax < cx { ax } else { cx } } else { if bx < cx { bx } else { cx } };
        let y0 = if ay < by { if ay < cy { ay } else { cy } } else { if by < cy { by } else { cy } };
        let x1 = if ax > bx { if ax > cx { ax } else { cx } } else { if bx > cx { bx } else { cx } };
        let y1 = if ay > by { if ay > cy { ay } else { cy } } else { if by > cy { by } else { cy } };

        let min_z = z_order(x0, y0, min_x, min_y, inv_size);
        let max_z = z_order(x1, y1, min_x, min_y, inv_size);

        let mut p = self.nodes[ear].prev_z;
        let mut n = self.nodes[ear].next_z;

        while let (Some(pu), Some(nu)) = (p, n) {
            if !(self.nodes[pu].z >= min_z && self.nodes[nu].z <= max_z) {
                break;
            }
            let (px, py) = (self.nodes[pu].x, self.nodes[pu].y);
            if px >= x0
                && px <= x1
                && py >= y0
                && py <= y1
                && pu != a
                && pu != c
                && point_in_triangle(ax, ay, bx, by, cx, cy, px, py)
                && self.area(self.nodes[pu].prev, pu, self.nodes[pu].next) >= 0.0
            {
                return false;
            }
            p = self.nodes[pu].prev_z;

            let (nx, ny) = (self.nodes[nu].x, self.nodes[nu].y);
            if nx >= x0
                && nx <= x1
                && ny >= y0
                && ny <= y1
                && nu != a
                && nu != c
                && point_in_triangle(ax, ay, bx, by, cx, cy, nx, ny)
                && self.area(self.nodes[nu].prev, nu, self.nodes[nu].next) >= 0.0
            {
                return false;
            }
            n = self.nodes[nu].next_z;
        }

        while let Some(pu) = p {
            if self.nodes[pu].z < min_z {
                break;
            }
            let (px, py) = (self.nodes[pu].x, self.nodes[pu].y);
            if px >= x0
                && px <= x1
                && py >= y0
                && py <= y1
                && pu != a
                && pu != c
                && point_in_triangle(ax, ay, bx, by, cx, cy, px, py)
                && self.area(self.nodes[pu].prev, pu, self.nodes[pu].next) >= 0.0
            {
                return false;
            }
            p = self.nodes[pu].prev_z;
        }

        while let Some(nu) = n {
            if self.nodes[nu].z > max_z {
                break;
            }
            let (nx, ny) = (self.nodes[nu].x, self.nodes[nu].y);
            if nx >= x0
                && nx <= x1
                && ny >= y0
                && ny <= y1
                && nu != a
                && nu != c
                && point_in_triangle(ax, ay, bx, by, cx, cy, nx, ny)
                && self.area(self.nodes[nu].prev, nu, self.nodes[nu].next) >= 0.0
            {
                return false;
            }
            n = self.nodes[nu].next_z;
        }

        true
    }

    fn index_curve(&mut self, start: usize, min_x: f64, min_y: f64, inv_size: f64) {
        let mut p = start;
        loop {
            if self.nodes[p].z == 0 {
                self.nodes[p].z = z_order(self.nodes[p].x, self.nodes[p].y, min_x, min_y, inv_size);
            }
            self.nodes[p].prev_z = Some(self.nodes[p].prev);
            self.nodes[p].next_z = Some(self.nodes[p].next);
            p = self.nodes[p].next;
            if p == start {
                break;
            }
        }
        let pz = self.nodes[p].prev_z.unwrap();
        self.nodes[pz].next_z = None;
        self.nodes[p].prev_z = None;
        self.sort_linked(p);
    }

    /// Simon Tatham's merge sort over nextZ/prevZ links.
    fn sort_linked(&mut self, list: usize) {
        let mut list = Some(list);
        let mut in_size = 1usize;
        loop {
            let mut p = list;
            list = None;
            let mut tail: Option<usize> = None;
            let mut num_merges = 0;
            while let Some(pu) = p {
                num_merges += 1;
                let mut q = Some(pu);
                let mut p_size = 0;
                for _ in 0..in_size {
                    p_size += 1;
                    q = q.and_then(|qi| self.nodes[qi].next_z);
                    if q.is_none() {
                        break;
                    }
                }
                let mut q_size = in_size;
                let mut p_cur = Some(pu);
                while p_size > 0 || (q_size > 0 && q.is_some()) {
                    let e;
                    if p_size != 0
                        && (q_size == 0
                            || q.is_none()
                            || self.nodes[p_cur.unwrap()].z <= self.nodes[q.unwrap()].z)
                    {
                        e = p_cur.unwrap();
                        p_cur = self.nodes[e].next_z;
                        p_size -= 1;
                    } else {
                        e = q.unwrap();
                        q = self.nodes[e].next_z;
                        q_size -= 1;
                    }
                    if let Some(t) = tail {
                        self.nodes[t].next_z = Some(e);
                    } else {
                        list = Some(e);
                    }
                    self.nodes[e].prev_z = tail;
                    tail = Some(e);
                }
                p = q;
            }
            if let Some(t) = tail {
                self.nodes[t].next_z = None;
            }
            in_size *= 2;
            if num_merges <= 1 {
                break;
            }
        }
    }

    fn cure_local_intersections(&mut self, start: usize, triangles: &mut Vec<usize>) -> Option<usize> {
        let mut start = start;
        let mut p = start;
        loop {
            let a = self.nodes[p].prev;
            let b = self.nodes[self.nodes[p].next].next;
            if !self.equals(a, b)
                && self.intersects(a, p, self.nodes[p].next, b)
                && self.locally_inside(a, b)
                && self.locally_inside(b, a)
            {
                triangles.push(self.nodes[a].i / DIM);
                triangles.push(self.nodes[p].i / DIM);
                triangles.push(self.nodes[b].i / DIM);
                let pnext = self.nodes[p].next;
                self.remove_node(p);
                self.remove_node(pnext);
                p = b;
                start = b;
            }
            p = self.nodes[p].next;
            if p == start {
                break;
            }
        }
        self.filter_points(Some(p), None)
    }

    fn sign(num: f64) -> i32 {
        if num > 0.0 {
            1
        } else if num < 0.0 {
            -1
        } else {
            0
        }
    }

    fn on_segment(&self, p: usize, q: usize, r: usize) -> bool {
        let (p, q, r) = (&self.nodes[p], &self.nodes[q], &self.nodes[r]);
        q.x <= p.x.max(r.x) && q.x >= p.x.min(r.x) && q.y <= p.y.max(r.y) && q.y >= p.y.min(r.y)
    }

    fn intersects(&self, p1: usize, q1: usize, p2: usize, q2: usize) -> bool {
        let o1 = Self::sign(self.area(p1, q1, p2));
        let o2 = Self::sign(self.area(p1, q1, q2));
        let o3 = Self::sign(self.area(p2, q2, p1));
        let o4 = Self::sign(self.area(p2, q2, q1));
        if o1 != o2 && o3 != o4 {
            return true;
        }
        if o1 == 0 && self.on_segment(p1, p2, q1) {
            return true;
        }
        if o2 == 0 && self.on_segment(p1, q2, q1) {
            return true;
        }
        if o3 == 0 && self.on_segment(p2, p1, q2) {
            return true;
        }
        if o4 == 0 && self.on_segment(p2, q1, q2) {
            return true;
        }
        false
    }

    fn intersects_polygon(&self, a: usize, b: usize) -> bool {
        let mut p = a;
        loop {
            let pn = self.nodes[p].next;
            if self.nodes[p].i != self.nodes[a].i
                && self.nodes[pn].i != self.nodes[a].i
                && self.nodes[p].i != self.nodes[b].i
                && self.nodes[pn].i != self.nodes[b].i
                && self.intersects(p, pn, a, b)
            {
                return true;
            }
            p = pn;
            if p == a {
                break;
            }
        }
        false
    }

    fn locally_inside(&self, a: usize, b: usize) -> bool {
        let (ap, an) = (self.nodes[a].prev, self.nodes[a].next);
        if self.area(ap, a, an) < 0.0 {
            self.area(a, b, an) >= 0.0 && self.area(a, ap, b) >= 0.0
        } else {
            self.area(a, b, ap) < 0.0 || self.area(a, an, b) < 0.0
        }
    }

    fn middle_inside(&self, a: usize, b: usize) -> bool {
        let mut p = a;
        let mut inside = false;
        let px = (self.nodes[a].x + self.nodes[b].x) / 2.0;
        let py = (self.nodes[a].y + self.nodes[b].y) / 2.0;
        loop {
            let (px_, py_, nx_, ny_) = (
                self.nodes[p].x,
                self.nodes[p].y,
                self.nodes[self.nodes[p].next].x,
                self.nodes[self.nodes[p].next].y,
            );
            if ((py_ > py) != (ny_ > py)) && ny_ != py_ && (px < (nx_ - px_) * (py - py_) / (ny_ - py_) + px_) {
                inside = !inside;
            }
            p = self.nodes[p].next;
            if p == a {
                break;
            }
        }
        inside
    }

    fn is_valid_diagonal(&self, a: usize, b: usize) -> bool {
        let (an, ap, bp) = (self.nodes[a].next, self.nodes[a].prev, self.nodes[b].prev);
        self.nodes[an].i != self.nodes[b].i
            && self.nodes[ap].i != self.nodes[b].i
            && !self.intersects_polygon(a, b)
            && (self.locally_inside(a, b)
                && self.locally_inside(b, a)
                && self.middle_inside(a, b)
                && (self.area(ap, a, bp) != 0.0 || self.area(a, bp, b) != 0.0)
                || self.equals(a, b)
                    && self.area(ap, a, an) > 0.0
                    && self.area(self.nodes[b].prev, b, self.nodes[b].next) > 0.0)
    }

    fn split_polygon(&mut self, a: usize, b: usize) -> usize {
        let (ai, ax, ay) = (self.nodes[a].i, self.nodes[a].x, self.nodes[a].y);
        let (bi, bx, by) = (self.nodes[b].i, self.nodes[b].x, self.nodes[b].y);
        let a2 = self.new_node(ai, ax, ay);
        let b2 = self.new_node(bi, bx, by);
        let an = self.nodes[a].next;
        let bp = self.nodes[b].prev;

        self.nodes[a].next = b;
        self.nodes[b].prev = a;

        self.nodes[a2].next = an;
        self.nodes[an].prev = a2;

        self.nodes[b2].next = a2;
        self.nodes[a2].prev = b2;

        self.nodes[bp].next = b2;
        self.nodes[b2].prev = bp;

        b2
    }

    fn split_earcut(&mut self, start: usize, triangles: &mut Vec<usize>, min_x: f64, min_y: f64, inv_size: f64) {
        let mut a = start;
        loop {
            let mut b = self.nodes[self.nodes[a].next].next;
            while b != self.nodes[a].prev {
                if self.nodes[a].i != self.nodes[b].i && self.is_valid_diagonal(a, b) {
                    let c = self.split_polygon(a, b);
                    let a2 = self.filter_points(Some(a), Some(self.nodes[a].next));
                    let c2 = self.filter_points(Some(c), Some(self.nodes[c].next));
                    self.earcut_linked(a2, triangles, min_x, min_y, inv_size, 0);
                    self.earcut_linked(c2, triangles, min_x, min_y, inv_size, 0);
                    return;
                }
                b = self.nodes[b].next;
            }
            a = self.nodes[a].next;
            if a == start {
                break;
            }
        }
    }

    fn earcut_linked(&mut self, ear: Option<usize>, triangles: &mut Vec<usize>, min_x: f64, min_y: f64, inv_size: f64, pass: u8) {
        let mut ear = match ear {
            Some(e) => e,
            None => return,
        };
        if pass == 0 && inv_size != 0.0 {
            self.index_curve(ear, min_x, min_y, inv_size);
        }
        let mut stop = ear;
        while self.nodes[ear].prev != self.nodes[ear].next {
            let prev = self.nodes[ear].prev;
            let next = self.nodes[ear].next;

            let good = if inv_size != 0.0 {
                self.is_ear_hashed(ear, min_x, min_y, inv_size)
            } else {
                self.is_ear(ear)
            };
            if good {
                triangles.push(self.nodes[prev].i / DIM);
                triangles.push(self.nodes[ear].i / DIM);
                triangles.push(self.nodes[next].i / DIM);
                self.remove_node(ear);
                ear = self.nodes[next].next;
                stop = ear;
                continue;
            }
            ear = next;
            if ear == stop {
                if pass == 0 {
                    let f = self.filter_points(Some(ear), None);
                    self.earcut_linked(f, triangles, min_x, min_y, inv_size, 1);
                } else if pass == 1 {
                    let f = self.filter_points(Some(ear), None);
                    if let Some(f) = f {
                        let e2 = self.cure_local_intersections(f, triangles);
                        self.earcut_linked(e2, triangles, min_x, min_y, inv_size, 2);
                    }
                } else if pass == 2 {
                    self.split_earcut(ear, triangles, min_x, min_y, inv_size);
                }
                break;
            }
        }
    }
}

/// earcut(data) with dim=2 and no holes: triangle vertex indices.
pub fn earcut(data: &[f64]) -> Vec<usize> {
    let mut ec = Earcut { nodes: Vec::new() };
    let outer_len = data.len();
    let outer_node = ec.linked_list(data, 0, outer_len, true);
    let mut triangles = Vec::new();
    let outer_node = match outer_node {
        Some(n) if ec.nodes[n].next != ec.nodes[n].prev => n,
        _ => return triangles,
    };

    #[allow(unused_assignments)]
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (0.0, 0.0, 0.0, 0.0);
    let mut inv_size = 0.0;
    if data.len() > 80 * DIM {
        min_x = data[0];
        max_x = data[0];
        min_y = data[1];
        max_y = data[1];
        let mut i = DIM;
        while i < outer_len {
            let x = data[i];
            let y = data[i + 1];
            if x < min_x {
                min_x = x;
            }
            if y < min_y {
                min_y = y;
            }
            if x > max_x {
                max_x = x;
            }
            if y > max_y {
                max_y = y;
            }
            i += DIM;
        }
        inv_size = (max_x - min_x).max(max_y - min_y);
        inv_size = if inv_size != 0.0 { 32767.0 / inv_size } else { 0.0 };
    }

    ec.earcut_linked(Some(outer_node), &mut triangles, min_x, min_y, inv_size, 0);
    triangles
}

