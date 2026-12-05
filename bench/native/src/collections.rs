//! bench/collections.js with std's `HashMap` and `HashSet` (the default hasher). Every checksum
//! of the JS is a sum, so the order of iteration (insertion order in a JS `Map`) does not show.
use std::collections::{HashMap, HashSet};
use std::hint::black_box;

fn string_keys(n: i64) -> i64 {
    let mut m = HashMap::new();
    for i in 0..n {
        m.insert(format!("key{i}"), i);
    }
    let mut sum = 0;
    for i in 0..n {
        sum += m[&format!("key{i}")];
    }
    for i in (0..n).step_by(3) {
        m.remove(&format!("key{i}"));
    }
    for i in 0..n {
        if m.contains_key(&format!("key{i}")) {
            sum += 1;
        }
    }
    for i in (0..n).step_by(3) {
        m.insert(format!("key{i}"), -i);
    }
    sum + m.len() as i64
}

fn int_keys(n: i64) -> i64 {
    let mut m = HashMap::new();
    for i in 0..n {
        m.insert(i * 7, i);
    }
    let mut sum = 0;
    for k in 0..4 {
        for i in 0..n {
            sum += m[&(i * 7)];
        }
        for i in (0..n).step_by(2) {
            m.remove(&(i * 7));
        }
        for i in 0..2 * n {
            if m.contains_key(&(i * 7)) {
                sum += 1;
            }
        }
        for i in (0..n).step_by(2) {
            m.insert(i * 7, i + k);
        }
    }
    sum + m.len() as i64
}

fn membership(n: i64) -> i64 {
    let mut s = HashSet::new();
    for i in 0..n {
        s.insert((i * 31) % (2 * n));
    }
    let mut hits = 0;
    for _ in 0..8 {
        for i in 0..2 * n {
            if s.contains(&i) {
                hits += 1;
            }
        }
    }
    for i in (0..n).step_by(2) {
        s.remove(&i);
    }
    for i in 0..2 * n {
        if s.contains(&i) {
            hits += 1;
        }
    }
    hits + s.len() as i64
}

fn iterate(n: i64, rounds: i64) -> i64 {
    let mut m = HashMap::new();
    let mut s = HashSet::new();
    for i in 0..n {
        m.insert(i, i & 255);
        s.insert(i * 3);
    }
    let mut sum = 0;
    for _ in 0..rounds {
        m.values().for_each(|v| sum += v);
        for (k, v) in &m {
            sum += k & v;
        }
        for k in m.keys() {
            sum += k & 7;
        }
        for v in &s {
            sum += v & 3;
        }
    }
    sum
}

pub fn main() -> f64 {
    let n = black_box(20000);
    let mut sum = 0;
    for _ in 0..4 {
        sum += string_keys(n);
        sum += int_keys(n);
        sum += membership(n);
    }
    sum += iterate(black_box(10000), 20);
    sum as f64
}
