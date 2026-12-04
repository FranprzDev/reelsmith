//! Rust port of flubber 0.4.2 (MIT (c) 2017 Noah Veltman) and the pieces of
//! svgpath 2.2.1 (MIT, fontello) and svg-path-properties 0.2.2 (MIT, phrogz)
//! that flubber's string API uses. Ports follow the JS exactly, quirks included,
//! so outputs match the vendored JS bit-for-bit on the parity goldens.

#![allow(dead_code)]

pub mod add;
pub mod earcut;
pub mod fdlibm;
pub mod interpolate;
pub mod math;
pub mod multiple;
pub mod normalize;
pub mod order;
pub mod pathprops;
pub mod rotate;
#[cfg(test)]
mod parity_tests;
pub mod svg;
pub mod topology;
pub mod triangulate;
pub mod svgpath;
