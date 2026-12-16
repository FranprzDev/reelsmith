//! Synthesised instruments (no samples): booms, taiko, a brass-like "braam", whooshes, swells, ticks, snare, hats, pads and
//! a vowel-ish choir. Each returns a mono signal; noise comes from the score's seeded generator, so a render is repeatable.
use super::{Score, dsp, dsp::Kind, hz};
use std::f64::consts::PI;

fn tt(sc: &Score, d: f64) -> Vec<f64> {
    (0..(d * sc.sr) as usize).map(|i| i as f64 / sc.sr).collect()
}
fn phase_of(sc: &Score, f: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut acc = 0.0;
    f.map(|v| {
        acc += v;
        2.0 * PI * acc / sc.sr
    })
    .collect()
}

pub fn boom(sc: &mut Score, dur: f64, f0: f64, f1: f64, dec: f64, drive: f64) -> Vec<f64> {
    let t = tt(sc, dur);
    let ph = phase_of(sc, t.iter().map(|x| f1 + (f0 - f1) * (-x * 9.0).exp()));
    let n = sc.noise(t.len());
    let click = dsp::filt(&n, 2, Kind::Low(2500.0), sc.sr);
    let drive_tanh = drive.tanh();
    t.iter().enumerate().map(|(i, x)| ((drive * (ph[i].sin() * (-x * dec).exp() + click[i] * (-x * 60.0).exp() * 0.5)).tanh()) / drive_tanh).collect()
}

pub fn taiko(sc: &mut Score, g: f64, f0: f64, f1: f64) -> Vec<f64> {
    let t = tt(sc, 0.9);
    let ph = phase_of(sc, t.iter().map(|x| f1 + (f0 - f1) * (-x * 28.0).exp()));
    let n1 = sc.noise(t.len());
    let skin = dsp::filt(&n1, 2, Kind::Band(120.0, 900.0), sc.sr);
    let n2 = sc.noise(t.len());
    let slap = dsp::filt(&n2, 2, Kind::High(2000.0), sc.sr);
    t.iter().enumerate().map(|(i, x)| (1.5 * (ph[i].sin() * (-x * 6.5).exp() + skin[i] * (-x * 30.0).exp() * 0.9 + slap[i] * (-x * 90.0).exp() * 0.25)).tanh() * g).collect()
}
pub fn taiko_d(sc: &mut Score, g: f64) -> Vec<f64> {
    taiko(sc, g, 150.0, 58.0)
}

/// time-varying low-pass by blocks (each block filtered with 1200 samples of history), like the Python score
fn sweep_lp(sc: &Score, s: &[f64], cut: impl Fn(usize) -> f64, band: Option<f64>) -> Vec<f64> {
    let blk = if band.is_some() { 1200 } else { 2400 };
    let mut out = vec![0.0; s.len()];
    let mut a = 0;
    while a < s.len() {
        let b = (a + blk).min(s.len());
        let st = a.saturating_sub(1200);
        let f = cut(a);
        let kind = match band {
            Some(_) => Kind::Band(f * 0.6, (f * 1.6).min(20000.0)),
            None => Kind::Low(f),
        };
        let y = dsp::filt(&s[st..b], 2, kind, sc.sr);
        out[a..b].copy_from_slice(&y[y.len() - (b - a)..]);
        a = b;
    }
    out
}

pub fn braam(sc: &mut Score, root: f64, dur: f64) -> Vec<f64> {
    let t = tt(sc, dur);
    let mut s = vec![0.0; t.len()];
    for m in [root, root + 7.0, root + 12.0, root + 15.0, root + 19.0] {
        for det in [-0.12, 0.0, 0.11] {
            let f = hz(m + det);
            let g = if m == root { 0.9 } else { 0.6 };
            for (i, x) in t.iter().enumerate() {
                let ph = (f * x) % 1.0;
                s[i] += (2.0 * ph - 1.0) * g;
            }
        }
    }
    let cut = |i: usize| {
        let x = i as f64 / sc.sr;
        250.0 + 2600.0 * (-x * 1.4).exp() * (x / 0.15).min(1.0)
    };
    let f = sweep_lp(sc, &s, cut, None);
    let ph = phase_of(sc, t.iter().map(|x| 30.0 + 30.0 * (-x * 3.0).exp()));
    t.iter().enumerate().map(|(i, x)| ((f[i] * (x / 0.04).min(1.0) * (-x * 0.7).exp() * 0.35).tanh() * 1.2) + ph[i].sin() * (-x * 0.9).exp() * 0.9).collect()
}

pub fn whoosh(sc: &mut Score, dur: f64, f0: f64, f1: f64, rev: bool) -> Vec<f64> {
    let t = tt(sc, dur);
    let n = sc.noise(t.len());
    let sr = sc.sr;
    let out = sweep_lp(sc, &n, |i| f0 * (f1 / f0).powf((i as f64 / sr) / dur), Some(1.0));
    t.iter().enumerate().map(|(i, x)| out[i] * if !rev { (x / dur).powf(2.5) } else { (1.0 - x / dur).max(0.0).powf(1.5) * (x / 0.05).min(1.0) }).collect()
}

pub fn rev_swell(sc: &mut Score, dur: f64) -> Vec<f64> {
    let t = tt(sc, dur);
    let n = sc.noise(t.len());
    let h = dsp::filt(&n, 2, Kind::High(1500.0), sc.sr);
    t.iter().enumerate().map(|(i, x)| h[i] * (x / dur).powi(3)).collect()
}

pub fn tick(sc: &mut Score, hi: bool) -> Vec<f64> {
    let t = tt(sc, 0.05);
    let f = if hi { 3200.0 } else { 2400.0 };
    let n = sc.noise(t.len());
    let b = dsp::filt(&n, 2, Kind::Band(2500.0, 7000.0), sc.sr);
    t.iter().enumerate().map(|(i, x)| ((2.0 * PI * f * x).sin() * 0.6 + b[i] * 0.6) * (-x * 140.0).exp()).collect()
}

pub fn snare(sc: &mut Score, g: f64) -> Vec<f64> {
    let n = (0.35 * sc.sr) as usize;
    let noise = sc.noise(n);
    let b = dsp::filt(&noise, 2, Kind::Band(900.0, 8000.0), sc.sr);
    (0..n).map(|i| {
        let x = i as f64 / sc.sr;
        (b[i] * (-x * 16.0).exp() + (2.0 * PI * 190.0 * x).sin() * (-x * 25.0).exp() * 0.6) * g
    }).collect()
}

pub fn hat(sc: &mut Score) -> Vec<f64> {
    let n = (0.06 * sc.sr) as usize;
    let noise = sc.noise(n);
    let h = dsp::filt(&noise, 2, Kind::High(7000.0), sc.sr);
    (0..n).map(|i| {
        let x = i as f64 / sc.sr;
        h[i] * (-x * 80.0).exp()
    }).collect()
}

/// a sine "pluck" (decaying sine at midi note `m`). One pass, no time vector: the bed builds hundreds of these
/// per render and the vector only ever fed this loop.
pub fn ping(sc: &Score, m: f64, dur: f64, dec: f64, amp: f64) -> Vec<f64> {
    let n = (dur * sc.sr) as usize;
    let w = 2.0 * PI * hz(m);
    (0..n).map(|i| {
        let x = i as f64 / sc.sr;
        (w * x).sin() * (-x * dec).exp() * amp
    }).collect()
}

pub fn pad_voice(sc: &mut Score, midis: &[f64], dur: f64, bright: f64, att: f64, rel: f64) -> Vec<f64> {
    let t = tt(sc, dur + rel);
    // the phases are a recurrence per detune and the rng draws must stay in order, so they are built first; the
    // harmonic sum is then per sample, which is what makes it the expensive part and lets it spread over the cores
    let mut voices: Vec<(Vec<f64>, Vec<f64>)> = Vec::new();
    for &m in midis {
        for det in [-0.07, 0.0, 0.08] {
            let f = hz(m + det);
            let r0 = sc.random() * 6.0;
            let ph: Vec<f64> = {
                let mut acc = 0.0;
                t.iter().map(|x| {
                    acc += f * (1.0 + 0.003 * (2.0 * PI * 5.1 * x + r0).sin());
                    acc / sc.sr
                })
                .collect()
            };
            let ws: Vec<f64> = (1..7).map(|k| 1.0 / (k as f64).powf(1.6 - 0.5 * bright)).collect();
            voices.push((ph, ws));
        }
    }
    let mut s = vec![0.0; t.len()];
    dsp::par_fill(&mut s, |base, part| {
        for (j, o) in part.iter_mut().enumerate() {
            let i = base + j;
            let mut acc = 0.0;
            for (ph, ws) in &voices {
                for (ki, w) in ws.iter().enumerate() {
                    acc += (2.0 * PI * (ki + 1) as f64 * ph[i]).sin() * w;
                }
            }
            *o = acc;
        }
    });
    let norm = (midis.len() * 3) as f64;
    t.iter().enumerate().map(|(i, x)| s[i] * (x / att).min(1.0) * ((dur + rel - x) / rel).clamp(0.0, 1.0) / norm).collect()
}

pub fn choir(sc: &mut Score, midis: &[f64], dur: f64, att: f64, rel: f64) -> Vec<f64> {
    let t = tt(sc, dur + rel);
    let mut s = vec![0.0; t.len()];
    for &m in midis {
        let f0 = hz(m);
        for det in [-0.1f64, 0.1] {
            let r0 = sc.random() * 6.0;
            let fd = f0 * 2f64.powf(det / 12.0);
            let ph: Vec<f64> = {
                let mut acc = 0.0;
                t.iter().map(|x| {
                    acc += fd * (1.0 + 0.006 * (2.0 * PI * 5.5 * x + r0).sin());
                    acc / sc.sr
                })
                .collect()
            };
            for k in 1..14 {
                let fk = k as f64 * f0;
                let w = (-((fk - 700.0) / 260.0).powi(2)).exp() + 0.6 * (-((fk - 1150.0) / 300.0).powi(2)).exp() + 0.15 / k as f64;
                for i in 0..t.len() {
                    s[i] += w * (2.0 * PI * k as f64 * ph[i]).sin();
                }
            }
        }
    }
    let norm = (midis.len() * 2) as f64;
    t.iter().enumerate().map(|(i, x)| s[i] * (x / att).min(1.0) * ((dur + rel - x) / rel).clamp(0.0, 1.0) / norm).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the pad as it was written before the sample range was spread over the cores: one pass per harmonic
    fn reference_pad_voice(sc: &mut Score, midis: &[f64], dur: f64, bright: f64, att: f64, rel: f64) -> Vec<f64> {
        let t = tt(sc, dur + rel);
        let mut s = vec![0.0; t.len()];
        for &m in midis {
            for det in [-0.07, 0.0, 0.08] {
                let f = hz(m + det);
                let r0 = sc.random() * 6.0;
                let ph: Vec<f64> = {
                    let mut acc = 0.0;
                    t.iter().map(|x| {
                        acc += f * (1.0 + 0.003 * (2.0 * PI * 5.1 * x + r0).sin());
                        acc / sc.sr
                    })
                    .collect()
                };
                for k in 1..7 {
                    let w = 1.0 / (k as f64).powf(1.6 - 0.5 * bright);
                    for i in 0..t.len() {
                        s[i] += (2.0 * PI * k as f64 * ph[i]).sin() * w;
                    }
                }
            }
        }
        let norm = (midis.len() * 3) as f64;
        t.iter().enumerate().map(|(i, x)| s[i] * (x / att).min(1.0) * ((dur + rel - x) / rel).clamp(0.0, 1.0) / norm).collect()
    }

    #[test]
    fn pad_voice_matches_reference_bits() {
        // long enough to take the parallel path
        for (dur, rel) in [(1.0, 0.5), (0.3, 0.2)] {
            let midis = [57.0, 60.0, 64.0];
            let mut a = Score::new(48000, dur + rel, 7);
            let mut b = Score::new(48000, dur + rel, 7);
            let x = pad_voice(&mut a, &midis, dur, 0.35, 0.25, rel);
            let y = reference_pad_voice(&mut b, &midis, dur, 0.35, 0.25, rel);
            assert_bits_eq(&x, &y, &format!("pad_voice dur={dur} rel={rel}"));
        }
    }

    fn assert_bits_eq(a: &[f64], b: &[f64], what: &str) {
        assert_eq!(a.len(), b.len(), "{what} length");
        for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            assert_eq!(x.to_bits(), y.to_bits(), "{what}[{i}]: {x:?} vs {y:?}");
        }
    }

    fn reference_boom(sc: &mut Score, dur: f64, f0: f64, f1: f64, dec: f64, drive: f64) -> Vec<f64> {
        let t = tt(sc, dur);
        let ph = phase_of(sc, t.iter().map(|x| f1 + (f0 - f1) * (-x * 9.0).exp()));
        let n = sc.noise(t.len());
        let click = dsp::filt(&n, 2, Kind::Low(2500.0), sc.sr);
        t.iter().enumerate().map(|(i, x)| ((drive * (ph[i].sin() * (-x * dec).exp() + click[i] * (-x * 60.0).exp() * 0.5)).tanh()) / drive.tanh()).collect()
    }

    #[test]
    fn boom_matches_reference_bits() {
        let mut a = Score::new(48000, 4.0, 42);
        let mut b = Score::new(48000, 4.0, 42);
        let ra = reference_boom(&mut a, 0.5, 60.0, 40.0, 3.0, 1.5);
        let rb = boom(&mut b, 0.5, 60.0, 40.0, 3.0, 1.5);
        assert_bits_eq(&ra, &rb, "boom");
    }

    #[test]
    #[ignore]
    fn bench_boom() {
        use std::hint::black_box;
        use std::time::Instant;
        let reps = 50;
        let t0 = Instant::now();
        let mut a = 0.0;
        for _ in 0..reps {
            let mut sc = Score::new(48000, 4.0, 42);
            a += black_box(reference_boom(&mut sc, 0.5, 60.0, 40.0, 3.0, 1.5))[0];
        }
        let tr = t0.elapsed();
        let t1 = Instant::now();
        let mut b = 0.0;
        for _ in 0..reps {
            let mut sc = Score::new(48000, 4.0, 42);
            b += black_box(boom(&mut sc, 0.5, 60.0, 40.0, 3.0, 1.5))[0];
        }
        let tc = t1.elapsed();
        assert_eq!(a.to_bits(), b.to_bits());
        eprintln!("boom: reference {tr:?}, candidate {tc:?}");
    }

}
