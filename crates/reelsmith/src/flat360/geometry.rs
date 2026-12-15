//! The geometry and the tracker behind `flatten_360`: equirectangular (2:1) footage in, a flat rectilinear
//! frame out that keeps a moving subject in shot.
//!
//! Nothing here touches ffmpeg or another crate, so the projection, the detector and the smoothing filter
//! can be tested on their own with hand-built frames.

use std::f64::consts::PI;

pub const DEG: f64 = PI / 180.0;

/// Never look further up or down than this: at the poles an equirect frame has no horizontal detail left.
const MAX_LAT: f64 = 82.0;

/// A direction on the sphere, in degrees. `lon` is 0 at the centre column of the equirect frame and grows
/// to the right (looking at the right edge of the frame is +90); `lat` is 0 at the horizon and grows up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LonLat {
    pub lon: f64,
    pub lat: f64,
}

impl LonLat {
    pub fn new(lon: f64, lat: f64) -> Self {
        Self { lon: wrap_lon(lon), lat: lat.clamp(-MAX_LAT, MAX_LAT) }
    }

    pub fn unit(self) -> [f64; 3] {
        let (lo, la) = (self.lon * DEG, self.lat * DEG);
        [lo.sin() * la.cos(), la.sin(), lo.cos() * la.cos()]
    }

    pub fn from_unit(d: [f64; 3]) -> Self {
        let lon = d[0].atan2(d[2]) / DEG;
        let lat = d[1].clamp(-1.0, 1.0).asin() / DEG;
        Self::new(lon, lat)
    }

    /// The angle between two directions, in degrees.
    pub fn angle_to(self, other: Self) -> f64 {
        let (a, b) = (self.unit(), other.unit());
        let dot = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
        dot.acos() / DEG
    }
}

/// Wraps a longitude into `[-180, 180)`.
pub fn wrap_lon(lon: f64) -> f64 {
    let mut l = (lon + 180.0) % 360.0;
    if l < 0.0 {
        l += 360.0;
    }
    l - 180.0
}

/// Where a direction sits in an equirect frame, as fractional pixel coordinates (0.5 = the centre of the
/// first pixel). X wraps around, Y is clamped to the frame.
pub fn equirect_px(at: LonLat, w: usize, h: usize) -> (f64, f64) {
    let x = (at.lon / 360.0 + 0.5) * w as f64;
    let y = (0.5 - at.lat / 180.0) * h as f64;
    (x, y)
}

/// The direction of a pixel in an equirect frame.
pub fn px_lonlat(x: f64, y: f64, w: usize, h: usize) -> LonLat {
    LonLat::new((x / w as f64 - 0.5) * 360.0, (0.5 - y / h as f64) * 180.0)
}

/// A rectilinear camera looking at `LonLat` with a horizontal field of view, rendering `ow` x `oh` pixels.
///
/// The sampling map is built once per pitch: a yaw change is exactly a horizontal shift of the equirect
/// frame (lon = lon_cam + yaw), so panning costs one add per pixel and never re-runs the trigonometry.
/// Pitch is not linear, so it rebuilds the map when it moves more than a fraction of a degree.
pub struct Projector {
    pub sw: usize,
    pub sh: usize,
    pub ow: usize,
    pub oh: usize,
    pub fov_deg: f64,
    pitch_deg: f64,
    xs: Vec<f32>,
    ys: Vec<f32>,
}

impl Projector {
    pub fn new(sw: usize, sh: usize, ow: usize, oh: usize, fov_deg: f64, pitch_deg: f64) -> Self {
        let tan_h = (fov_deg * DEG / 2.0).tan();
        let tan_v = tan_h * oh as f64 / ow as f64;
        let pitch_deg = pitch_deg.clamp(-MAX_LAT, MAX_LAT);
        let (sp, cp) = ((pitch_deg * DEG).sin(), (pitch_deg * DEG).cos());
        let mut xs = vec![0.0f32; ow * oh];
        let mut ys = vec![0.0f32; ow * oh];
        for oy in 0..oh {
            let v = ((oy as f64 + 0.5) / oh as f64) * 2.0 - 1.0;
            let y_cam = -v * tan_v;
            for ox in 0..ow {
                let u = ((ox as f64 + 0.5) / ow as f64) * 2.0 - 1.0;
                let x_cam = u * tan_h;
                // pitch the camera-space ray up by `pitch_deg` (Rx(-pitch))
                let y0 = y_cam * cp + sp;
                let z0 = -y_cam * sp + cp;
                let n = (x_cam * x_cam + y0 * y0 + z0 * z0).sqrt();
                let (dx, dy, dz) = (x_cam / n, y0 / n, z0 / n);
                let at = LonLat::new(dx.atan2(dz) / DEG, dy.asin() / DEG);
                let (x, y) = equirect_px(at, sw, sh);
                xs[oy * ow + ox] = x as f32;
                ys[oy * ow + ox] = y as f32;
            }
        }
        Self { sw, sh, ow, oh, fov_deg, pitch_deg, xs, ys }
    }

    pub fn pitch_deg(&self) -> f64 {
        self.pitch_deg
    }

    /// True when a new pitch is far enough from the current one to be worth rebuilding the map.
    pub fn needs_rebuild(&self, pitch_deg: f64) -> bool {
        (pitch_deg.clamp(-MAX_LAT, MAX_LAT) - self.pitch_deg).abs() > 0.35
    }

    /// Renders one frame: `src` is `sw` x `sh` RGB24, `out` is `ow` x `oh` RGB24.
    pub fn render(&self, src: &[u8], out: &mut [u8], yaw_deg: f64) {
        let swf = self.sw as f64;
        let shift = yaw_deg / 360.0 * swf;
        let max_y = (self.sh - 1) as f64;
        for i in 0..self.ow * self.oh {
            let x = (self.xs[i] as f64 + shift).rem_euclid(swf);
            let y = (self.ys[i] as f64).clamp(0.0, max_y);
            let x0 = x.floor() as usize;
            let fx = x - x0 as f64;
            let x1 = if x0 + 1 >= self.sw { 0 } else { x0 + 1 };
            let y0 = y.floor() as usize;
            let fy = y - y0 as f64;
            let y1 = (y0 + 1).min(self.sh - 1);
            let o = i * 3;
            for c in 0..3 {
                let a = src[(y0 * self.sw + x0) * 3 + c] as f64;
                let b = src[(y0 * self.sw + x1) * 3 + c] as f64;
                let d = src[(y1 * self.sw + x0) * 3 + c] as f64;
                let e = src[(y1 * self.sw + x1) * 3 + c] as f64;
                let top = a + (b - a) * fx;
                let bottom = d + (e - d) * fx;
                out[o + c] = (top + (bottom - top) * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// A subject found in one frame.
#[derive(Clone, Copy, Debug)]
pub struct Detection {
    pub at: LonLat,
    /// Absolute motion of the peak cell, 0-255 luma.
    pub peak: f32,
    /// Peak over the frame's mean motion: a lone subject stands out, a pan or a crowd does not.
    pub ratio: f32,
}

/// Finds the moving subject: a running average of the frame is the background, and what differs from it is
/// the candidate. A subject that never moves is not found, and the caller is expected to say so.
pub struct Tracker {
    gw: usize,
    gh: usize,
    bg: Vec<f32>,
    started: bool,
    alpha: f32,
    min_peak: f32,
    min_ratio: f32,
}

impl Tracker {
    pub fn new(gw: usize, gh: usize) -> Self {
        Self { gw, gh, bg: vec![0.0; gw * gh], started: false, alpha: 0.06, min_peak: 7.0, min_ratio: 1.9 }
    }

    pub fn is_warm(&self) -> bool {
        self.started
    }

    /// Feeds one RGB24 frame. `None` on the warm-up frame and whenever nothing stands out.
    pub fn update(&mut self, rgb: &[u8], sw: usize, sh: usize) -> Option<Detection> {
        let mut gray = vec![0f32; self.gw * self.gh];
        gray_grid(rgb, sw, sh, self.gw, self.gh, &mut gray);
        if !self.started {
            self.bg = gray;
            self.started = true;
            return None;
        }
        let mut motion = vec![0f32; self.gw * self.gh];
        for i in 0..motion.len() {
            motion[i] = (gray[i] - self.bg[i]).abs();
        }
        let blurred = blur3x3(&motion, self.gw, self.gh);
        for (b, g) in self.bg.iter_mut().zip(&gray) {
            *b = *b * (1.0 - self.alpha) + g * self.alpha;
        }
        let mut peak = 0f32;
        let mut peak_at = 0usize;
        let mut sum = 0f64;
        for (i, v) in blurred.iter().enumerate() {
            sum += *v as f64;
            if *v > peak {
                peak = *v;
                peak_at = i;
            }
        }
        let mean = (sum / blurred.len() as f64) as f32;
        let ratio = peak / mean.max(0.5);
        if peak < self.min_peak || ratio < self.min_ratio {
            return None;
        }
        let (px, py) = (peak_at % self.gw, peak_at / self.gw);
        let (rx, ry) = ((self.gw / 8).max(2), (self.gh / 8).max(2));
        let floor = peak * 0.45;
        let mut acc = [0f64; 3];
        for gy in py.saturating_sub(ry)..(py + ry + 1).min(self.gh) {
            for gx in 0..self.gw {
                let dx = wrapped_cell_distance(gx, px, self.gw);
                if dx > rx {
                    continue;
                }
                let v = blurred[gy * self.gw + gx];
                if v < floor {
                    continue;
                }
                let at = px_lonlat(gx as f64 + 0.5, gy as f64 + 0.5, self.gw, self.gh);
                let u = at.unit();
                let w = (v - floor) as f64;
                acc[0] += u[0] * w;
                acc[1] += u[1] * w;
                acc[2] += u[2] * w;
            }
        }
        let n = (acc[0] * acc[0] + acc[1] * acc[1] + acc[2] * acc[2]).sqrt();
        if n < 1e-9 {
            return None;
        }
        Some(Detection { at: LonLat::from_unit([acc[0] / n, acc[1] / n, acc[2] / n]), peak, ratio })
    }
}

fn wrapped_cell_distance(a: usize, b: usize, n: usize) -> usize {
    let d = a.abs_diff(b);
    d.min(n - d)
}

/// Box-averages an RGB24 frame into a `gw` x `gh` luma grid.
pub fn gray_grid(rgb: &[u8], sw: usize, sh: usize, gw: usize, gh: usize, out: &mut [f32]) {
    for gy in 0..gh {
        let y0 = gy * sh / gh;
        let y1 = (((gy + 1) * sh).div_ceil(gh)).min(sh).max(y0 + 1);
        for gx in 0..gw {
            let x0 = gx * sw / gw;
            let x1 = (((gx + 1) * sw).div_ceil(gw)).min(sw).max(x0 + 1);
            let mut acc = 0u64;
            let mut n = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * sw + x) * 3;
                    acc += (rgb[i] as u64 * 2126 + rgb[i + 1] as u64 * 7152 + rgb[i + 2] as u64 * 722) / 10000;
                    n += 1;
                }
            }
            out[gy * gw + gx] = if n == 0 { 0.0 } else { acc as f32 / n as f32 };
        }
    }
}

fn blur3x3(src: &[f32], gw: usize, gh: usize) -> Vec<f32> {
    let mut out = vec![0f32; src.len()];
    for y in 0..gh {
        for x in 0..gw {
            let mut acc = 0f32;
            for dy in -1i32..=1 {
                let ny = y as i32 + dy;
                if ny < 0 || ny >= gh as i32 {
                    continue;
                }
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).rem_euclid(gw as i32) as usize;
                    acc += src[ny as usize * gw + nx];
                }
            }
            out[y * gw + x] = acc / 9.0;
        }
    }
    out
}

/// Smoothing on the unit sphere: an alpha-beta filter that follows the subject's motion instead of only chasing
/// its position, so a subject walking at a steady pace sits in the middle instead of trailing behind, with a cap on
/// how fast the camera may pan. Working on unit vectors (not degrees) means a subject crossing the seam at ±180° is
/// followed across it, never the long way round.
pub struct Smoother {
    dir: [f64; 3],
    vel: [f64; 3],
    alpha: f64,
    beta: f64,
    max_step_deg: f64,
    prev_target: Option<[f64; 3]>,
}

impl Smoother {
    /// `smoothing` 0..1: 0 follows the subject frame by frame, 0.95 is very steady and lags more.
    /// `max_pan_deg_s` caps the angular speed of the camera.
    pub fn new(smoothing: f64, max_pan_deg_s: f64, fps: f64) -> Self {
        let alpha = (1.0 - smoothing.clamp(0.0, 0.98)).clamp(0.02, 1.0);
        Self { dir: [0.0, 0.0, 1.0], vel: [0.0; 3], alpha, beta: 0.25, max_step_deg: max_pan_deg_s / fps.max(1.0), prev_target: None }
    }

    pub fn update(&mut self, target: LonLat) -> LonLat {
        let t = target.unit();
        let Some(prev_target) = self.prev_target else {
            self.prev_target = Some(t);
            self.dir = t;
            return LonLat::from_unit(t);
        };
        self.prev_target = Some(t);
        // the subject's own motion, smoothed, so noise in the detector does not shake the camera
        for i in 0..3 {
            self.vel[i] = self.vel[i] * (1.0 - self.beta) + (t[i] - prev_target[i]) * self.beta;
        }
        // aim where the subject is going to be: an exponential filter alone trails a steady subject by
        // (1 - alpha) / alpha frames
        let lead = (1.0 - self.alpha) / self.alpha;
        let mut aim = [0f64; 3];
        for i in 0..3 {
            aim[i] = t[i] + self.vel[i] * lead;
        }
        let n = (aim[0] * aim[0] + aim[1] * aim[1] + aim[2] * aim[2]).sqrt();
        if n < 1e-9 {
            return LonLat::from_unit(self.dir);
        }
        for v in &mut aim {
            *v /= n;
        }
        let prev = self.dir;
        let mut next = [0f64; 3];
        for i in 0..3 {
            next[i] = prev[i] * (1.0 - self.alpha) + aim[i] * self.alpha;
        }
        let n = (next[0] * next[0] + next[1] * next[1] + next[2] * next[2]).sqrt();
        if n < 1e-9 {
            return LonLat::from_unit(prev);
        }
        for v in &mut next {
            *v /= n;
        }
        let dot = (prev[0] * next[0] + prev[1] * next[1] + prev[2] * next[2]).clamp(-1.0, 1.0);
        let angle = dot.acos() / DEG;
        if angle > self.max_step_deg && angle > 1e-9 {
            let t = self.max_step_deg / angle;
            let (s0, s1) = (((1.0 - t) * angle * DEG).sin(), (t * angle * DEG).sin());
            let s = (angle * DEG).sin();
            let mut clamped = [0f64; 3];
            for i in 0..3 {
                clamped[i] = (prev[i] * s0 + next[i] * s1) / s;
            }
            let n = (clamped[0] * clamped[0] + clamped[1] * clamped[1] + clamped[2] * clamped[2]).sqrt();
            for v in &mut clamped {
                *v /= n;
            }
            next = clamped;
        }
        self.dir = next;
        LonLat::from_unit(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(src: &mut [u8], w: usize, h: usize, at: LonLat, radius: usize, color: [u8; 3]) {
        let (cx, cy) = equirect_px(at, w, h);
        for y in 0..h {
            for x in 0..w {
                let dx = (x as f64 - cx).abs();
                let dx = dx.min(w as f64 - dx);
                let dy = y as f64 - cy;
                if dx * dx + dy * dy <= (radius * radius) as f64 {
                    let i = (y * w + x) * 3;
                    src[i..i + 3].copy_from_slice(&color);
                }
            }
        }
    }

    fn pixel(buf: &[u8], w: usize, x: usize, y: usize) -> [u8; 3] {
        let i = (y * w + x) * 3;
        [buf[i], buf[i + 1], buf[i + 2]]
    }

    /// A thin vertical line across the whole frame: a narrow feature projects without the stretch a wide one
    /// gets, so where it lands can be compared with the closed-form answer.
    fn paint_vline(src: &mut [u8], w: usize, h: usize, lon: f64, half_px: f64) {
        let cx = equirect_px(LonLat::new(lon, 0.0), w, h).0;
        for y in 0..h {
            for x in 0..w {
                let dx = (x as f64 + 0.5 - cx).abs();
                let dx = dx.min(w as f64 - dx);
                if dx <= half_px {
                    let i = (y * w + x) * 3;
                    src[i..i + 3].copy_from_slice(&[255, 255, 255]);
                }
            }
        }
    }

    /// A thin horizontal line across the whole frame.
    fn paint_hline(src: &mut [u8], w: usize, h: usize, lat: f64, half_px: f64) {
        let cy = equirect_px(LonLat::new(0.0, lat), w, h).1;
        for y in 0..h {
            if (y as f64 + 0.5 - cy).abs() > half_px {
                continue;
            }
            for x in 0..w {
                let i = (y * w + x) * 3;
                src[i..i + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
    }

    fn luma(p: [u8; 3]) -> f64 {
        (p[0] as f64 * 0.2126 + p[1] as f64 * 0.7152 + p[2] as f64 * 0.0722) / 255.0
    }

    /// Brightness-weighted centre of a row, in fractional pixels.
    fn centroid_x(buf: &[u8], w: usize, row: usize) -> f64 {
        let mut acc = 0.0;
        let mut weight = 0.0;
        for x in 0..w {
            let v = luma(pixel(buf, w, x, row));
            acc += (x as f64 + 0.5) * v;
            weight += v;
        }
        acc / weight.max(1e-9)
    }

    /// Brightness-weighted centre of a column, in fractional pixels.
    fn centroid_y(buf: &[u8], w: usize, h: usize, col: usize) -> f64 {
        let mut acc = 0.0;
        let mut weight = 0.0;
        for y in 0..h {
            let v = luma(pixel(buf, w, col, y));
            acc += (y as f64 + 0.5) * v;
            weight += v;
        }
        acc / weight.max(1e-9)
    }

    #[test]
    fn lonlat_roundtrips_through_a_unit_vector() {
        for (lon, lat) in [(0.0, 0.0), (45.0, 20.0), (-179.0, -60.0), (179.0, 10.0), (123.4, 0.0)] {
            let a = LonLat::new(lon, lat);
            let b = LonLat::from_unit(a.unit());
            assert!((wrap_lon(b.lon - a.lon)).abs() < 1e-9, "{a:?} -> {b:?}");
            assert!((b.lat - a.lat).abs() < 1e-9, "{a:?} -> {b:?}");
        }
    }

    #[test]
    fn wrap_lon_covers_the_seam() {
        assert!((wrap_lon(181.0) - -179.0).abs() < 1e-9);
        assert!((wrap_lon(-181.0) - 179.0).abs() < 1e-9);
        assert!((wrap_lon(360.0) - 0.0).abs() < 1e-9);
        assert!((wrap_lon(-180.0) - -180.0).abs() < 1e-9);
    }

    #[test]
    fn equirect_px_and_back() {
        let (w, h) = (720, 360);
        for (lon, lat) in [(0.0, 0.0), (90.0, -45.0), (-135.0, 30.0)] {
            let at = LonLat::new(lon, lat);
            let (x, y) = equirect_px(at, w, h);
            let back = px_lonlat(x, y, w, h);
            assert!((wrap_lon(back.lon - at.lon)).abs() < 1e-9);
            assert!((back.lat - at.lat).abs() < 1e-9);
        }
        assert_eq!(equirect_px(LonLat::new(0.0, 0.0), w, h), (360.0, 180.0));
    }

    #[test]
    fn the_look_direction_lands_in_the_middle_of_the_frame() {
        let (sw, sh) = (720, 360);
        let mut src = vec![0u8; sw * sh * 3];
        let target = LonLat::new(40.0, 12.0);
        paint(&mut src, sw, sh, target, 10, [255, 255, 255]);
        let (ow, oh) = (320, 180);
        let mut out = vec![0u8; ow * oh * 3];

        let p = Projector::new(sw, sh, ow, oh, 60.0, target.lat);
        p.render(&src, &mut out, target.lon);
        let centre = pixel(&out, ow, ow / 2, oh / 2);
        assert!(centre[0] > 200, "centre should show the subject, got {centre:?}");

        // looking somewhere else leaves it out of shot
        p.render(&src, &mut out, target.lon + 120.0);
        let centre = pixel(&out, ow, ow / 2, oh / 2);
        assert!(centre[0] < 40, "centre should be background, got {centre:?}");
    }

    #[test]
    fn a_yaw_of_half_the_field_of_view_lands_halfway_across() {
        // with a 90 degree horizontal field of view, lon 22.5 sits at u = tan(22.5) / tan(45)
        let (sw, sh) = (1440, 720);
        let mut src = vec![0u8; sw * sh * 3];
        paint_vline(&mut src, sw, sh, 22.5, 1.0);
        let (ow, oh) = (400, 225);
        let mut out = vec![0u8; ow * oh * 3];
        let p = Projector::new(sw, sh, ow, oh, 90.0, 0.0);
        p.render(&src, &mut out, 0.0);
        let expected = ((22.5f64 * DEG).tan() / (45f64 * DEG).tan() + 1.0) / 2.0 * ow as f64;
        let found = centroid_x(&out, ow, oh / 2);
        assert!((found - expected).abs() < 2.0, "expected column {expected:.1}, found {found:.1}");
    }

    #[test]
    fn pitch_moves_the_horizon_up_and_down() {
        let (sw, sh) = (720, 360);
        let mut up = vec![0u8; sw * sh * 3];
        paint_hline(&mut up, sw, sh, 10.0, 1.0);
        let mut down = vec![0u8; sw * sh * 3];
        paint_hline(&mut down, sw, sh, -10.0, 1.0);
        let (ow, oh) = (320, 180);
        let mut out = vec![0u8; ow * oh * 3];
        let p = Projector::new(sw, sh, ow, oh, 90.0, 0.0);
        p.render(&up, &mut out, 0.0);
        let above = centroid_y(&out, ow, oh, ow / 2);
        p.render(&down, &mut out, 0.0);
        let below = centroid_y(&out, ow, oh, ow / 2);
        assert!(above < (oh / 2) as f64, "a subject above the horizon should sit in the top half, got row {above}");
        assert!(below > (oh / 2) as f64, "a subject below the horizon should sit in the bottom half, got row {below}");
        assert!((above + below - (oh - 1) as f64).abs() < 2.0, "rows {above} and {below} are not symmetric in {oh}");
        // and the value matches the closed form: v = sin(lat) / tan(v/2)
        let tan_v = (45f64 * DEG).tan() * oh as f64 / ow as f64;
        let expected = (1.0 - (10f64 * DEG).sin() / tan_v) / 2.0 * oh as f64;
        assert!((above - expected).abs() < 2.0, "expected row {expected:.1}, found {above:.1}");
    }

    #[test]
    fn the_top_edge_of_a_16_9_frame_is_the_vertical_field_of_view() {
        // fov 90 horizontal on 16:9 gives tan(v/2) = tan(45) * 9/16, so the top edge is 29.36 degrees up
        let lat = ((45f64 * DEG).tan() * 9.0 / 16.0).atan() / DEG;
        let (sw, sh) = (1440, 720);
        let mut src = vec![0u8; sw * sh * 3];
        paint(&mut src, sw, sh, LonLat::new(0.0, lat), 10, [255, 255, 255]);
        let (ow, oh) = (320, 180);
        let mut out = vec![0u8; ow * oh * 3];
        let p = Projector::new(sw, sh, ow, oh, 90.0, 0.0);
        p.render(&src, &mut out, 0.0);
        let row = centroid_y(&out, ow, oh, ow / 2);
        // the line straddles the top edge, so its centre is clipped up to a few rows down
        assert!(row <= 6.0, "a subject at the top edge should land on row 0, got {row}");
    }

    #[test]
    fn a_subject_at_the_seam_is_rendered_across_it() {
        let (sw, sh) = (720, 360);
        let mut src = vec![0u8; sw * sh * 3];
        paint(&mut src, sw, sh, LonLat::new(179.0, 0.0), 10, [255, 255, 255]);
        let (ow, oh) = (320, 180);
        let mut out = vec![0u8; ow * oh * 3];
        let p = Projector::new(sw, sh, ow, oh, 60.0, 0.0);
        p.render(&src, &mut out, 179.0);
        assert!(pixel(&out, ow, ow / 2, oh / 2)[0] > 200);
        // and from the other side of the seam the same subject is the same subject
        p.render(&src, &mut out, -181.0);
        assert!(pixel(&out, ow, ow / 2, oh / 2)[0] > 200);
    }

    #[test]
    fn the_tracker_finds_a_moving_subject() {
        let (sw, sh) = (640, 320);
        let (gw, gh) = (160, 80);
        let mut t = Tracker::new(gw, gh);
        let mut frame = vec![40u8; sw * sh * 3];
        assert!(t.update(&frame, sw, sh).is_none(), "the first frame only sets the background");
        assert!(t.is_warm());
        paint(&mut frame, sw, sh, LonLat::new(-30.0, 5.0), 24, [250, 250, 250]);
        let d = t.update(&frame, sw, sh).expect("a bright blob on a flat background is a subject");
        assert!(d.at.angle_to(LonLat::new(-30.0, 5.0)) < 4.0, "found {:?}", d.at);
        assert!(d.ratio > 2.0, "ratio {}", d.ratio);
    }

    #[test]
    fn the_tracker_finds_a_subject_at_the_seam() {
        let (sw, sh) = (640, 320);
        let mut t = Tracker::new(160, 80);
        let mut frame = vec![40u8; sw * sh * 3];
        t.update(&frame, sw, sh);
        paint(&mut frame, sw, sh, LonLat::new(178.0, 0.0), 24, [250, 250, 250]);
        let d = t.update(&frame, sw, sh).expect("subject at the seam");
        assert!(d.at.angle_to(LonLat::new(178.0, 0.0)) < 4.0, "found {:?}", d.at);
    }

    #[test]
    fn a_flat_frame_has_no_subject() {
        let (sw, sh) = (640, 320);
        let mut t = Tracker::new(160, 80);
        let frame = vec![90u8; sw * sh * 3];
        t.update(&frame, sw, sh);
        assert!(t.update(&frame, sw, sh).is_none());
        // noise alone is not a subject either
        let mut noisy = vec![0u8; sw * sh * 3];
        for (i, v) in noisy.iter_mut().enumerate() {
            *v = 80 + ((i * 37) % 11) as u8;
        }
        t.update(&noisy, sw, sh);
        assert!(t.update(&noisy, sw, sh).is_none());
    }

    #[test]
    fn smoothing_crosses_the_seam_the_short_way() {
        let mut s = Smoother::new(0.8, 1000.0, 30.0);
        let mut last = s.update(LonLat::new(178.0, 0.0));
        for _ in 0..40 {
            last = s.update(LonLat::new(-178.0, 0.0));
            assert!(last.lon.abs() > 170.0, "the camera went the long way round: {:?}", last);
        }
        assert!(last.angle_to(LonLat::new(-178.0, 0.0)) < 2.0);
    }

    #[test]
    fn smoothing_caps_the_pan_speed() {
        let mut s = Smoother::new(0.0, 90.0, 30.0); // no smoothing, 90 deg/s at 30 fps = 3 deg/frame
        let mut last = s.update(LonLat::new(0.0, 0.0));
        for _ in 0..30 {
            let next = s.update(LonLat::new(90.0, 0.0));
            assert!(last.angle_to(next) <= 3.001, "moved {} deg in one frame", last.angle_to(next));
            last = next;
        }
    }

    #[test]
    fn smoothing_follows_a_steady_subject_without_trailing_it() {
        // a subject moving at a constant 0.5 deg/frame: the filter's own lag is compensated by the velocity term
        let mut s = Smoother::new(0.8, 1000.0, 30.0);
        let mut at = 0.0;
        for _ in 0..120 {
            at += 0.5;
            let out = s.update(LonLat::new(at, 0.0));
            assert!((out.lon - at).abs() < 1.0, "lagged to {:?} while the subject was at {at}", out);
        }
    }

    #[test]
    fn smoothing_settles_when_the_subject_stops() {
        // the velocity term predicts a little past a subject that stops dead; it has to come back, not drift away
        let mut s = Smoother::new(0.8, 1000.0, 30.0);
        let mut at = 0.0;
        for _ in 0..60 {
            at += 0.5;
            s.update(LonLat::new(at, 0.0));
        }
        let mut worst: f64 = 0.0;
        let mut last = LonLat::new(0.0, 0.0);
        for _ in 0..40 {
            last = s.update(LonLat::new(at, 0.0));
            worst = worst.max(last.lon - at);
        }
        assert!(worst < 1.5, "the camera drifted {worst:.2} deg past a stopped subject");
        assert!((last.lon - at).abs() < 0.5, "settled at {:?} for a subject at {at}", last);
    }

    #[test]
    fn gray_grid_averages_the_frame() {
        let (sw, sh) = (8, 4);
        let mut frame = vec![0u8; sw * sh * 3];
        for i in 0..sw * sh {
            frame[i * 3] = 200;
            frame[i * 3 + 1] = 200;
            frame[i * 3 + 2] = 200;
        }
        let mut grid = vec![0f32; 4];
        gray_grid(&frame, sw, sh, 2, 2, &mut grid);
        for v in grid {
            assert!((v - 200.0).abs() < 1.5, "got {v}");
        }
    }
}
