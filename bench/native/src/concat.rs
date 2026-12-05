//! bench/concat.js: strings built from short appends into a `String`.
use std::fmt::Write;
use std::hint::black_box;

/// The JS's `(seed * 1103515245 + 12345) & 0x7fffffff`, computed in doubles as JS computes it (the
/// product is rounded past 2^53), then cut to its low 31 bits.
fn next(seed: i64) -> i64 {
    let p = seed as f64 * 1103515245.0 + 12345.0;
    (p as i64) & 0x7fffffff
}

fn build_long(n: i32, mut seed: i64) -> String {
    let mut s = String::new();
    for i in 0..n {
        seed = next(seed);
        match i % 4 {
            0 => s.push_str("ab"),
            1 => write!(s, "{}", seed % 100).unwrap(),
            2 => write!(s, "<{}>", seed % 7).unwrap(),
            _ => s.push_str(", "),
        }
    }
    s
}

fn build_line(k: i32) -> String {
    let mut line = String::new();
    for j in 0..40 {
        line.push((97 + ((k + j) % 26)) as u8 as char);
    }
    format!("{k}:{line};")
}

pub fn main() -> f64 {
    let mut checksum = 0;
    for round in 0..black_box(60) {
        let s = build_long(20000, round as i64 + 1);
        checksum += s.len() + s.as_bytes()[s.len() >> 1] as usize;
        let mut lines = Vec::new();
        for k in 0..300 {
            lines.push(build_line(k + round));
        }
        let mut joined = String::new();
        for l in &lines {
            joined.push_str(l);
            joined.push('\n');
        }
        checksum += joined.len() + joined.as_bytes()[joined.len() - 7] as usize;
    }
    checksum as f64
}
