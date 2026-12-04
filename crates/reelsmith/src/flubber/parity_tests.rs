//! Parity tests: the Rust port must reproduce the vendored JS flubber's exact
//! output strings on the golden fixtures (generated with node from
//! crates/reelsmith/vendor/flubber.global.js).

use super::{interpolate, multiple};
use serde::Deserialize;

#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    mode: String,
    from: Vec<String>,
    to: Vec<String>,
    frames: Vec<Vec<String>>,
}

const T: [f64; 7] = [0.0, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0];

fn goldens() -> Goldens {
    serde_json::from_str(include_str!("../../tests/fixtures/morph_goldens.json")).unwrap()
}

#[test]
fn parity_pairs() {
    for case in goldens().cases {
        if case.mode != "pairs" {
            continue;
        }
        for (i, (f, to)) in case.from.iter().zip(case.to.iter()).enumerate() {
            let interp = interpolate::interpolate(f, to, 2.0).unwrap();
            for (ti, t) in T.iter().enumerate() {
                let got = interp.at(*t);
                let want = &case.frames[ti][i];
                assert_eq!(&got, want, "case from={f} t={t}");
            }
        }
    }
}

#[test]
fn parity_separate_combine() {
    for case in goldens().cases {
        let pieces = match case.mode.as_str() {
            "separate" => multiple::separate(&case.from[0], &case.to, 2.0).unwrap(),
            "combine" => multiple::combine(&case.from, &case.to[0], 2.0).unwrap(),
            _ => continue,
        };
        for (ti, t) in T.iter().enumerate() {
            for (i, p) in pieces.iter().enumerate() {
                let got = p.at(*t);
                let want = &case.frames[ti][i];
                assert_eq!(&got, want, "mode={} case0={} t={} piece={}", case.mode, case.from[0], t, i);
            }
        }
    }
}
