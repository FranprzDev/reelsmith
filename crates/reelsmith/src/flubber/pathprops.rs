//! Port of svg-path-properties 0.2.2 (MIT, phrogz): total length and
//! point-at-length over an SVG path string. Includes its quirks for parity.

#[derive(Debug, Clone)]
pub struct PSeg {
    pub cmd: char,
    pub args: Vec<f64>,
}

/// parse.js: split on command letters, chunk args into segments per command
/// (with the overloaded moveTo rule), numbers via its regex.
pub fn parse(string: &str) -> Vec<PSeg> {
    let chars: Vec<char> = string.chars().collect();
    let n = chars.len();
    let mut data = Vec::new();
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if !is_cmd(c) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < n && !is_cmd(chars[j]) {
            j += 1;
        }
        let mut args = parse_values(&chars[i + 1..j]);
        let mut cmd = c;
        let mut ty = c.to_ascii_lowercase();
        if ty == 'm' && args.len() > 2 {
            let first: Vec<f64> = args.drain(..2).collect();
            data.push(PSeg { cmd, args: first });
            ty = 'l';
            cmd = if cmd == 'm' { 'l' } else { 'L' };
        }
        let need = args_per_command(ty);
        loop {
            if args.len() == need {
                data.push(PSeg { cmd, args });
                break;
            }
            if args.len() < need {
                // parse.js throws 'malformed path data'; flubber surfaces it as an error.
                // We keep the partial segment out and stop, matching an exception path
                // only for inputs svgpath.toString would never produce.
                break;
            }
            let chunk: Vec<f64> = args.drain(..need).collect();
            data.push(PSeg { cmd, args: chunk });
        }
        i = j;
    }
    data
}

fn args_per_command(ty: char) -> usize {
    match ty {
        'a' => 7,
        'c' => 6,
        'h' => 1,
        'l' | 'm' => 2,
        'q' | 's' => 4,
        't' => 2,
        'v' => 1,
        _ => 0,
    }
}

fn is_cmd(c: char) -> bool {
    matches!(c.to_ascii_lowercase(), 'a' | 's' | 't' | 'v' | 'z' | 'q' | 'm' | 'h' | 'l' | 'c')
}

/// parseValues: regex /-?[0-9]*\.?[0-9]+(?:e[-+]?\d+)?/gi
fn parse_values(args: &[char]) -> Vec<f64> {
    let mut out = Vec::new();
    let n = args.len();
    let mut i = 0;
    while i < n {
        let start = i;
        // optional '-'
        if i < n && args[i] == '-' {
            i += 1;
        }
        // [0-9]*
        let int_start = i;
        while i < n && args[i].is_ascii_digit() {
            i += 1;
        }
        let int_len = i - int_start;
        // \.?[0-9]+ — dot only consumed when a digit follows
        let mut frac_len = 0;
        if i + 1 < n && args[i] == '.' && args[i + 1].is_ascii_digit() {
            i += 1;
            let fs = i;
            while i < n && args[i].is_ascii_digit() {
                i += 1;
            }
            frac_len = i - fs;
        }
        if int_len == 0 && frac_len == 0 {
            // no match at this position (regex engine would advance)
            i = start + 1;
            continue;
        }
        // (?:e[-+]?\d+)?
        if i < n && (args[i] == 'e' || args[i] == 'E') {
            let mut k = i + 1;
            if k < n && (args[k] == '-' || args[k] == '+') {
                k += 1;
            }
            let ds = k;
            while k < n && args[k].is_ascii_digit() {
                k += 1;
            }
            if k > ds {
                i = k;
            }
        }
        let text: String = args[start..i].iter().collect();
        out.push(text.parse::<f64>().unwrap_or(f64::NAN));
    }
    out
}

enum Fn {
    Linear { x0: f64, x1: f64, y0: f64, y1: f64 },
    Bezier(Bezier),
    Arc(ArcCurve),
    Null,
}

impl Fn {
    fn total_length(&self) -> f64 {
        match self {
            Fn::Linear { x0, x1, y0, y1 } => ((x0 - x1).powi(2) + (y0 - y1).powi(2)).sqrt(),
            Fn::Bezier(b) => b.length,
            Fn::Arc(a) => a.length,
            Fn::Null => 0.0,
        }
    }
    fn point_at_length(&self, pos: f64) -> (f64, f64) {
        match self {
            Fn::Linear { x0, x1, y0, y1 } => {
                let fraction = pos / ((x0 - x1).powi(2) + (y0 - y1).powi(2)).sqrt();
                (x0 + (x1 - x0) * fraction, y0 + (y1 - y0) * fraction)
            }
            Fn::Bezier(b) => b.point_at_length(pos),
            Fn::Arc(a) => a.point_at_length(pos),
            Fn::Null => (f64::NAN, f64::NAN),
        }
    }
}

struct Bezier {
    xs: [f64; 4],
    ys: [f64; 4],
    cubic: bool,
    length: f64,
}

// Gauss-Legendre abscissae and weights for n=20 (from bezier.js).
const GAUSS_T: [f64; 20] = [
    -0.07652652113349734, 0.07652652113349734, -0.22778585114164507, 0.22778585114164507,
    -0.37370608871541955, 0.37370608871541955, -0.5108670019508271, 0.5108670019508271,
    -0.636053680726515, 0.636053680726515, -0.7463319064601508, 0.7463319064601508,
    -0.8391169718222188, 0.8391169718222188, -0.912234428251326, 0.912234428251326,
    -0.9639719272779138, 0.9639719272779138, -0.9931285991850949, 0.9931285991850949,
];
const GAUSS_C: [f64; 20] = [
    0.15275338713072584, 0.15275338713072584, 0.14917298647260374, 0.14917298647260374,
    0.14209610931838204, 0.14209610931838204, 0.13168863844917664, 0.13168863844917664,
    0.11819453196151841, 0.11819453196151841, 0.10193011981724044, 0.10193011981724044,
    0.08327674157670475, 0.08327674157670475, 0.06267204833410907, 0.06267204833410907,
    0.04060142980038694, 0.04060142980038694, 0.017614007139152118, 0.017614007139152118,
];

impl Bezier {
    /// dx/dy None => quadratic (a,b,c). cubic otherwise.
    fn new(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64, d: Option<(f64, f64)>) -> Bezier {
        let (cubic, xs, ys) = match d {
            Some((dx, dy)) => (true, [ax, bx, cx, dx], [ay, by, cy, dy]),
            None => (false, [ax, bx, cx, f64::NAN], [ay, by, cy, f64::NAN]),
        };
        let length = if cubic {
            cubic_arc_length(&xs, &ys, 1.0)
        } else {
            quadratic_arc_length(&xs, &ys, 1.0)
        };
        Bezier { xs, ys, cubic, length }
    }
    fn arc_length(&self, t: f64) -> f64 {
        if self.cubic { cubic_arc_length(&self.xs, &self.ys, t) } else { quadratic_arc_length(&self.xs, &self.ys, t) }
    }
    fn point(&self, t: f64) -> (f64, f64) {
        if self.cubic {
            cubic_point(&self.xs, &self.ys, t)
        } else {
            quadratic_point(&self.xs, &self.ys, t)
        }
    }
    fn point_at_length(&self, length: f64) -> (f64, f64) {
        let t = t2length(length, self.length, self);
        self.point(t)
    }
}

fn quadratic_point(xs: &[f64], ys: &[f64], t: f64) -> (f64, f64) {
    let x = (1.0 - t) * (1.0 - t) * xs[0] + 2.0 * (1.0 - t) * t * xs[1] + t * t * xs[2];
    let y = (1.0 - t) * (1.0 - t) * ys[0] + 2.0 * (1.0 - t) * t * ys[1] + t * t * ys[2];
    (x, y)
}

fn cubic_point(xs: &[f64], ys: &[f64], t: f64) -> (f64, f64) {
    // JS bezier.js cubicPoint: exact evaluation order for bit parity.
    let x = (1.0 - t) * (1.0 - t) * (1.0 - t) * xs[0] + 3.0 * (1.0 - t) * (1.0 - t) * t * xs[1]
        + 3.0 * (1.0 - t) * t * t * xs[2] + t * t * t * xs[3];
    let y = (1.0 - t) * (1.0 - t) * (1.0 - t) * ys[0] + 3.0 * (1.0 - t) * (1.0 - t) * t * ys[1]
        + 3.0 * (1.0 - t) * t * t * ys[2] + t * t * t * ys[3];
    (x, y)
}

fn quadratic_arc_length(xs: &[f64; 4], ys: &[f64; 4], t: f64) -> f64 {
    let ax = xs[0] - 2.0 * xs[1] + xs[2];
    let ay = ys[0] - 2.0 * ys[1] + ys[2];
    let bx = 2.0 * xs[1] - 2.0 * xs[0];
    let by = 2.0 * ys[1] - 2.0 * ys[0];

    let big_a = 4.0 * (ax * ax + ay * ay);
    let big_b = 4.0 * (ax * bx + ay * by);
    let big_c = bx * bx + by * by;

    if big_a == 0.0 {
        return t * ((xs[2] - xs[0]).powi(2) + (ys[2] - ys[0]).powi(2)).sqrt();
    }
    let b = big_b / (2.0 * big_a);
    let c = big_c / big_a;
    let u = t + b;
    let k = c - b * b;

    (big_a.sqrt() / 2.0)
        * (u * (u * u + k).sqrt() - b * (b * b + k).sqrt()
            + k * super::fdlibm::log(((u + (u * u + k).sqrt()) / (b + (b * b + k).sqrt())).abs()))
}

fn cubic_arc_length(xs: &[f64; 4], ys: &[f64; 4], t: f64) -> f64 {
    let z = t / 2.0;
    let mut sum = 0.0;
    for i in 0..20 {
        let corrected_t = z * GAUSS_T[i] + z;
        sum += GAUSS_C[i] * b_speed(xs, ys, corrected_t);
    }
    z * sum
}

/// B(): magnitude of the first derivative at t.
fn b_speed(xs: &[f64; 4], ys: &[f64; 4], t: f64) -> f64 {
    let dxs = [3.0 * (xs[1] - xs[0]), 3.0 * (xs[2] - xs[1]), 3.0 * (xs[3] - xs[2])];
    let dys = [3.0 * (ys[1] - ys[0]), 3.0 * (ys[2] - ys[1]), 3.0 * (ys[3] - ys[2])];
    let (xb, yb) = quadratic_point(&dxs, &dys, t);
    (xb * xb + yb * yb).sqrt()
}

fn t2length(length: f64, total_length: f64, bz: &Bezier) -> f64 {
    let mut error = 1.0;
    let mut t = length / total_length;
    let mut step = (length - bz.arc_length(t)) / total_length;
    let mut guard = 0;
    while error > 0.001 {
        guard += 1;
        if guard > 500 {
            break;
        }
        let increased = bz.arc_length(t + step);
        let decreased = bz.arc_length(t - step);
        let increased_error = (length - increased).abs() / total_length;
        let decreased_error = (length - decreased).abs() / total_length;
        if increased_error < error {
            error = increased_error;
            t += step;
        } else if decreased_error < error {
            error = decreased_error;
            t -= step;
        } else {
            step /= 2.0;
        }
    }
    t
}

const TAU: f64 = std::f64::consts::PI * 2.0;

fn unit_vector_angle(ux: f64, uy: f64, vx: f64, vy: f64) -> f64 {
    let sign = if ux * vy - uy * vx < 0.0 { -1.0 } else { 1.0 };
    let mut dot = ux * vx + uy * vy;
    if dot > 1.0 {
        dot = 1.0;
    }
    if dot < -1.0 {
        dot = -1.0;
    }
    sign * dot.acos()
}

fn get_arc_center(x1: f64, y1: f64, x2: f64, y2: f64, fa: f64, fs: f64, rx: f64, ry: f64, sin_phi: f64, cos_phi: f64) -> (f64, f64, f64, f64) {
    let x1p = cos_phi * (x1 - x2) / 2.0 + sin_phi * (y1 - y2) / 2.0;
    let y1p = -sin_phi * (x1 - x2) / 2.0 + cos_phi * (y1 - y2) / 2.0;

    let rx_sq = rx * rx;
    let ry_sq = ry * ry;
    let x1p_sq = x1p * x1p;
    let y1p_sq = y1p * y1p;

    let mut radicant = (rx_sq * ry_sq) - (rx_sq * y1p_sq) - (ry_sq * x1p_sq);
    if radicant < 0.0 {
        radicant = 0.0;
    }
    radicant /= (rx_sq * y1p_sq) + (ry_sq * x1p_sq);
    radicant = radicant.sqrt() * if fa == fs { -1.0 } else { 1.0 };

    let cxp = radicant * rx / ry * y1p;
    let cyp = radicant * -ry / rx * x1p;

    let cx = cos_phi * cxp - sin_phi * cyp + (x1 + x2) / 2.0;
    let cy = sin_phi * cxp + cos_phi * cyp + (y1 + y2) / 2.0;

    let v1x = (x1p - cxp) / rx;
    let v1y = (y1p - cyp) / ry;
    let v2x = (-x1p - cxp) / rx;
    let v2y = (-y1p - cyp) / ry;

    let theta1 = unit_vector_angle(1.0, 0.0, v1x, v1y);
    let mut delta_theta = unit_vector_angle(v1x, v1y, v2x, v2y);

    if fs == 0.0 && delta_theta > 0.0 {
        delta_theta -= TAU;
    }
    if fs == 1.0 && delta_theta < 0.0 {
        delta_theta += TAU;
    }
    (cx, cy, theta1, delta_theta)
}

fn approximate_unit_arc(theta1: f64, delta_theta: f64) -> [f64; 8] {
    let alpha = 4.0 / 3.0 * (delta_theta / 4.0).tan();
    let x1 = theta1.cos();
    let y1 = theta1.sin();
    let x2 = (theta1 + delta_theta).cos();
    let y2 = (theta1 + delta_theta).sin();
    [x1, y1, x1 - y1 * alpha, y1 + x1 * alpha, x2 + y2 * alpha, y2 - x2 * alpha, x2, y2]
}

fn a2c(x1: f64, y1: f64, rx_in: f64, ry_in: f64, phi: f64, fa: f64, fs: f64, x2: f64, y2: f64) -> Vec<[f64; 8]> {
    let sin_phi = (phi * TAU / 360.0).sin();
    let cos_phi = (phi * TAU / 360.0).cos();

    let x1p = cos_phi * (x1 - x2) / 2.0 + sin_phi * (y1 - y2) / 2.0;
    let y1p = -sin_phi * (x1 - x2) / 2.0 + cos_phi * (y1 - y2) / 2.0;

    if x1p == 0.0 && y1p == 0.0 {
        return Vec::new();
    }
    if rx_in == 0.0 || ry_in == 0.0 {
        return Vec::new();
    }

    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }

    let cc = get_arc_center(x1, y1, x2, y2, fa, fs, rx, ry, sin_phi, cos_phi);
    let mut theta1 = cc.2;
    let mut delta_theta = cc.3;

    let segments = ((delta_theta.abs() / (TAU / 4.0)).ceil()).max(1.0);
    delta_theta /= segments;

    let mut result = Vec::new();
    let mut i = 0.0;
    while i < segments {
        result.push(approximate_unit_arc(theta1, delta_theta));
        theta1 += delta_theta;
        i += 1.0;
    }

    result
        .into_iter()
        .map(|curve| {
            let mut c = curve;
            for i in (0..8).step_by(2) {
                let x = c[i] * rx;
                let y = c[i + 1] * ry;
                let xp = cos_phi * x - sin_phi * y;
                let yp = sin_phi * x + cos_phi * y;
                c[i] = xp + cc.0;
                c[i + 1] = yp + cc.1;
            }
            c
        })
        .collect()
}

struct ArcCurve {
    length: f64,
    partial_lengths: Vec<f64>,
    curves: Vec<Bezier>,
}

impl ArcCurve {
    fn new(x0: f64, y0: f64, rx: f64, ry: f64, x_axis_rotate: f64, large_arc: f64, sweep: f64, x: f64, y: f64) -> ArcCurve {
        let mut length = 0.0;
        let mut partial_lengths = Vec::new();
        let mut curves = Vec::new();
        for d in a2c(x0, y0, rx, ry, x_axis_rotate, large_arc, sweep, x, y) {
            let curve = Bezier::new(d[0], d[1], d[2], d[3], d[4], d[5], Some((d[6], d[7])));
            let cl = curve.length;
            length += cl;
            partial_lengths.push(cl);
            curves.push(curve);
        }
        ArcCurve { length, partial_lengths, curves }
    }
    fn point_at_length(&self, fraction_length_in: f64) -> (f64, f64) {
        let mut fraction_length = fraction_length_in;
        if fraction_length < 0.0 {
            fraction_length = 0.0;
        } else if fraction_length > self.length {
            fraction_length = self.length;
        }
        let mut i = self.partial_lengths.len() as isize - 1;
        while i >= 0 && self.partial_lengths[i as usize] >= fraction_length && self.partial_lengths[i as usize] > 0.0 {
            i -= 1;
        }
        if i < self.partial_lengths.len() as isize - 1 {
            i += 1;
        }
        let mut length_offset = 0.0;
        for j in 0..i.max(0) as usize {
            length_offset += self.partial_lengths[j];
        }
        if i < 0 || i as usize >= self.curves.len() {
            return (f64::NAN, f64::NAN);
        }
        self.curves[i as usize].point_at_length(fraction_length - length_offset)
    }
}

pub struct PathProps {
    length: f64,
    partial_lengths: Vec<f64>,
    functions: Vec<Fn>,
}

/// svg-path-properties default export: build length tables over the path string.
pub fn new(svg_string: &str) -> PathProps {
    let mut length = 0.0;
    let mut partial_lengths = Vec::new();
    let mut functions: Vec<Fn> = Vec::new();

    let parsed = parse(svg_string);
    let mut cur = [0.0, 0.0];
    let mut prev_point = [0.0, 0.0];
    let mut ring_start = [0.0, 0.0];

    for i in 0..parsed.len() {
        let seg = &parsed[i];
        match seg.cmd {
            'M' => {
                cur = [seg.args[0], seg.args[1]];
                ring_start = cur;
                functions.push(Fn::Null);
            }
            'm' => {
                cur = [seg.args[0] + cur[0], seg.args[1] + cur[1]];
                ring_start = cur;
                functions.push(Fn::Null);
            }
            'L' => {
                length += ((cur[0] - seg.args[0]).powi(2) + (cur[1] - seg.args[1]).powi(2)).sqrt();
                functions.push(Fn::Linear { x0: cur[0], x1: seg.args[0], y0: cur[1], y1: seg.args[1] });
                cur = [seg.args[0], seg.args[1]];
            }
            'l' => {
                length += (seg.args[0].powi(2) + seg.args[1].powi(2)).sqrt();
                functions.push(Fn::Linear { x0: cur[0], x1: seg.args[0] + cur[0], y0: cur[1], y1: seg.args[1] + cur[1] });
                cur = [seg.args[0] + cur[0], seg.args[1] + cur[1]];
            }
            'H' => {
                length += (cur[0] - seg.args[0]).abs();
                functions.push(Fn::Linear { x0: cur[0], x1: seg.args[0], y0: cur[1], y1: cur[1] });
                cur[0] = seg.args[0];
            }
            'h' => {
                length += seg.args[0].abs();
                functions.push(Fn::Linear { x0: cur[0], x1: cur[0] + seg.args[0], y0: cur[1], y1: cur[1] });
                cur[0] += seg.args[0];
            }
            'V' => {
                length += (cur[1] - seg.args[0]).abs();
                functions.push(Fn::Linear { x0: cur[0], x1: cur[0], y0: cur[1], y1: seg.args[0] });
                cur[1] = seg.args[0];
            }
            'v' => {
                length += seg.args[0].abs();
                functions.push(Fn::Linear { x0: cur[0], x1: cur[0], y0: cur[1], y1: cur[1] + seg.args[0] });
                cur[1] += seg.args[0];
            }
            'z' | 'Z' => {
                length += ((ring_start[0] - cur[0]).powi(2) + (ring_start[1] - cur[1]).powi(2)).sqrt();
                functions.push(Fn::Linear { x0: cur[0], x1: ring_start[0], y0: cur[1], y1: ring_start[1] });
                cur = ring_start;
            }
            'C' => {
                let curve = Bezier::new(cur[0], cur[1], seg.args[0], seg.args[1], seg.args[2], seg.args[3], Some((seg.args[4], seg.args[5])));
                length += curve.length;
                cur = [seg.args[4], seg.args[5]];
                functions.push(Fn::Bezier(curve));
            }
            'c' => {
                let curve = Bezier::new(cur[0], cur[1], cur[0] + seg.args[0], cur[1] + seg.args[1], cur[0] + seg.args[2], cur[1] + seg.args[3], Some((cur[0] + seg.args[4], cur[1] + seg.args[5])));
                length += curve.length;
                cur = [seg.args[4] + cur[0], seg.args[5] + cur[1]];
                functions.push(Fn::Bezier(curve));
            }
            'S' => {
                let curve = if i > 0 && matches!(parsed[i - 1].cmd, 'C' | 'c' | 'S' | 's') {
                    let p = &parsed[i - 1].args;
                    Bezier::new(cur[0], cur[1], 2.0 * cur[0] - p[p.len() - 4], 2.0 * cur[1] - p[p.len() - 3], seg.args[0], seg.args[1], Some((seg.args[2], seg.args[3])))
                } else {
                    Bezier::new(cur[0], cur[1], cur[0], cur[1], seg.args[0], seg.args[1], Some((seg.args[2], seg.args[3])))
                };
                length += curve.length;
                cur = [seg.args[2], seg.args[3]];
                functions.push(Fn::Bezier(curve));
            }
            's' => {
                let curve = if i > 0 && matches!(parsed[i - 1].cmd, 'C' | 'c' | 'S' | 's') {
                    // uses previous curve's d - c via `curve` variable; approximate with parsed args:
                    // JS reads curve.d - curve.c of the *constructed* Bezier, which for absolute was
                    // (prev end) - (prev ctrl2). Using parsed args matches for absolute previous segments.
                    let p = &parsed[i - 1].args;
                    let pend = [p[p.len() - 2], p[p.len() - 1]];
                    let pctrl = [p[p.len() - 4], p[p.len() - 3]];
                    Bezier::new(cur[0], cur[1], cur[0] + pend[0] - pctrl[0], cur[1] + pend[1] - pctrl[1], cur[0] + seg.args[0], cur[1] + seg.args[1], Some((cur[0] + seg.args[2], cur[1] + seg.args[3])))
                } else {
                    Bezier::new(cur[0], cur[1], cur[0], cur[1], cur[0] + seg.args[0], cur[1] + seg.args[1], Some((cur[0] + seg.args[2], cur[1] + seg.args[3])))
                };
                length += curve.length;
                cur = [seg.args[2] + cur[0], seg.args[3] + cur[1]];
                functions.push(Fn::Bezier(curve));
            }
            'Q' => {
                let f = if cur[0] != seg.args[0] && cur[1] != seg.args[1] {
                    Fn::Bezier(Bezier::new(cur[0], cur[1], seg.args[0], seg.args[1], seg.args[2], seg.args[3], None))
                } else {
                    Fn::Linear { x0: seg.args[0], x1: seg.args[2], y0: seg.args[1], y1: seg.args[3] }
                };
                length += f.total_length();
                functions.push(f);
                cur = [seg.args[2], seg.args[3]];
                prev_point = [seg.args[0], seg.args[1]];
            }
            'q' => {
                let f = if !(seg.args[0] == 0.0 && seg.args[1] == 0.0) {
                    Fn::Bezier(Bezier::new(cur[0], cur[1], cur[0] + seg.args[0], cur[1] + seg.args[1], cur[0] + seg.args[2], cur[1] + seg.args[3], None))
                } else {
                    Fn::Linear { x0: cur[0] + seg.args[0], x1: cur[0] + seg.args[2], y0: cur[1] + seg.args[1], y1: cur[1] + seg.args[3] }
                };
                length += f.total_length();
                prev_point = [cur[0] + seg.args[0], cur[1] + seg.args[1]];
                cur = [seg.args[2] + cur[0], seg.args[3] + cur[1]];
                functions.push(f);
            }
            'T' => {
                let f = if i > 0 && matches!(parsed[i - 1].cmd, 'Q' | 'q' | 'T' | 't') {
                    Fn::Bezier(Bezier::new(cur[0], cur[1], 2.0 * cur[0] - prev_point[0], 2.0 * cur[1] - prev_point[1], seg.args[0], seg.args[1], None))
                } else {
                    Fn::Linear { x0: cur[0], x1: seg.args[0], y0: cur[1], y1: seg.args[1] }
                };
                length += f.total_length();
                prev_point = [2.0 * cur[0] - prev_point[0], 2.0 * cur[1] - prev_point[1]];
                cur = [seg.args[0], seg.args[1]];
                functions.push(f);
            }
            't' => {
                let f = if i > 0 && matches!(parsed[i - 1].cmd, 'Q' | 'q' | 'T' | 't') {
                    Fn::Bezier(Bezier::new(cur[0], cur[1], 2.0 * cur[0] - prev_point[0], 2.0 * cur[1] - prev_point[1], cur[0] + seg.args[0], cur[1] + seg.args[1], None))
                } else {
                    Fn::Linear { x0: cur[0], x1: cur[0] + seg.args[0], y0: cur[1], y1: cur[1] + seg.args[1] }
                };
                length += f.total_length();
                prev_point = [2.0 * cur[0] - prev_point[0], 2.0 * cur[1] - prev_point[1]];
                // upstream bug, kept for parity: y uses cur[0]
                cur = [seg.args[0] + cur[0], seg.args[1] + cur[0]];
                functions.push(f);
            }
            'A' => {
                let curve = ArcCurve::new(cur[0], cur[1], seg.args[0], seg.args[1], seg.args[2], seg.args[3], seg.args[4], seg.args[5], seg.args[6]);
                length += curve.length;
                cur = [seg.args[5], seg.args[6]];
                functions.push(Fn::Arc(curve));
            }
            'a' => {
                let curve = ArcCurve::new(cur[0], cur[1], seg.args[0], seg.args[1], seg.args[2], seg.args[3], seg.args[4], cur[0] + seg.args[5], cur[1] + seg.args[6]);
                length += curve.length;
                cur = [cur[0] + seg.args[5], cur[1] + seg.args[6]];
                functions.push(Fn::Arc(curve));
            }
            _ => {}
        }
        partial_lengths.push(length);
    }

    PathProps { length, partial_lengths, functions }
}

impl PathProps {
    pub fn get_total_length(&self) -> f64 {
        self.length
    }
    pub fn get_point_at_length(&self, fraction_length_in: f64) -> (f64, f64) {
        let mut fraction_length = fraction_length_in;
        if fraction_length < 0.0 {
            fraction_length = 0.0;
        } else if fraction_length > self.length {
            fraction_length = self.length;
        }
        let mut i = self.partial_lengths.len() as isize - 1;
        while i >= 0 && self.partial_lengths[i as usize] >= fraction_length && self.partial_lengths[i as usize] > 0.0 {
            i -= 1;
        }
        i += 1;
        let fraction = if i - 1 >= 0 { fraction_length - self.partial_lengths[(i - 1) as usize] } else { f64::NAN };
        if i < 0 || i as usize >= self.functions.len() {
            return (f64::NAN, f64::NAN);
        }
        self.functions[i as usize].point_at_length(fraction)
    }
}
