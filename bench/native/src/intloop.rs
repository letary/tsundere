//! bench/intloop.js: every value an int32.
use std::hint::black_box;

fn mix(n: i32) -> i32 {
    let mut s = 0;
    for i in 0..n {
        s = (s + (i ^ (i >> 3))) & 0xffff;
    }
    s
}

fn fill(a: &mut Vec<i32>, n: i32) {
    for i in 0..n {
        a.push((i * 13) & 1023);
    }
}

fn sum_array(a: &[i32], n: i32) -> i32 {
    let mut s = 0;
    for i in 0..n as usize {
        s = (s + a[i]) & 0xfffffff;
    }
    s
}

pub fn main() -> f64 {
    let n = black_box(1000000);
    let mut a = Vec::new();
    fill(&mut a, n);
    let mut t = 0;
    for _ in 0..8 {
        t = (t + mix(n) + sum_array(&a, n)) & 0xffffff;
    }
    t as f64
}
