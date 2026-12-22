//! The benchmark programs of bench/ in Rust, for the native column of docs/benchmarks.md: the same
//! algorithm, iteration counts and data layout as the typed source (structs of f64), the same
//! checksum. `bench-native <program>` runs one and prints what bench/driver.js prints: the
//! checksum, then the milliseconds `main` took, timed inside the process.
//!
//! The JS programs compute in doubles, so these do too: an integer checksum is an f64 here
//! as there, and the matrices stored as floats are computed in doubles and rounded at the store,
//! as a store into a Float32Array rounds. Inputs go through `black_box`, so nothing is computed
//! at compile time.

mod array;
mod classes;
mod collections;
mod concat;
mod fib;
mod hostcalls;
mod intloop;
mod json;
mod mandelbrot;
mod mat4;
mod mat4struct;
mod nbody;
mod parser;
mod particles;
mod raysphere;
mod sort;
mod vecmath;

use std::time::Instant;

/// Park-Miller, as the vector programs' `rand()`: every value exact in a double.
pub struct Rand(i64);

impl Rand {
    pub fn new(seed: i64) -> Rand {
        Rand(seed)
    }
    pub fn next(&mut self) -> f64 {
        self.0 = (self.0 * 16807) % 2147483647;
        self.0 as f64 / 2147483647.0
    }
}

fn main() {
    let name = std::env::args().nth(1).unwrap_or_default();
    let program: fn() -> f64 = match name.as_str() {
        "empty" => || 0.0,
        "array" => array::main,
        "classes" => classes::main,
        "collections" => collections::main,
        "concat" => concat::main,
        "fib" => fib::main,
        "intloop" => intloop::main,
        "json" => json::main,
        "mandelbrot" => mandelbrot::main,
        "mat4" => mat4::main,
        "mat4struct" => mat4struct::main,
        "nbody" => nbody::main,
        "parser" => parser::main,
        "particles" => particles::main,
        "raysphere" => raysphere::main,
        "sort" => sort::main,
        "vecmath" => vecmath::main,
        "hostcalls/empty" => hostcalls::empty,
        "hostcalls/set4" => hostcalls::set4_loop,
        "hostcalls/matrix" => hostcalls::matrix,
        _ => {
            eprintln!("bench-native: no program {name:?}");
            std::process::exit(2);
        }
    };
    let t0 = Instant::now();
    let r = program();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    println!("{r}");
    println!("{ms}");
}
