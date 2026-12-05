//! bench/array.js: a number array built with push, walked by functions that take closures, the
//! closures capturing and changing a variable of the caller.
use std::hint::black_box;

fn for_each(arr: &[i64], mut f: impl FnMut(i64, usize)) {
    for i in 0..arr.len() {
        f(arr[i], i);
    }
}

fn reduce(arr: &[i64], f: impl Fn(i64, i64) -> i64, init: i64) -> i64 {
    let mut acc = init;
    for i in 0..arr.len() {
        acc = f(acc, arr[i]);
    }
    acc
}

pub fn main() -> f64 {
    let n = black_box(100000);
    let mut total = 0;
    for round in 0..20 {
        let mut a = Vec::new();
        for i in 0..n {
            a.push((i * 7 + round) % 1000);
        }
        let mut sum = 0;
        for_each(&a, |v, i| sum += v * (i as i64 & 3));
        for i in 0..a.len() {
            a[i] += 1;
        }
        let s2 = reduce(&a, |acc, v| acc + v, 0);
        total += sum + s2;
    }
    total as f64
}
