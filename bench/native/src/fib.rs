//! bench/fib.js.
use std::hint::black_box;

fn fib(n: i32) -> i32 {
    if n < 2 {
        return n;
    }
    fib(n - 1) + fib(n - 2)
}

pub fn main() -> f64 {
    fib(black_box(35)) as f64
}
