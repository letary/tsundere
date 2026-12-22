//! bench/sort.js: numbers sorted ascending, descending and by their decimal text (JS's default
//! order), records by a field, strings. Rust's stable sort throughout, as JS's is.
use std::hint::black_box;

/// The JS's `(seed * 1103515245 + 12345) & 0x7fffffff`, computed in doubles as JS computes it (the
/// product is rounded past 2^53), then cut to its low 31 bits.
fn next(seed: i64) -> i64 {
    let p = seed as f64 * 1103515245.0 + 12345.0;
    (p as i64) & 0x7fffffff
}

fn numbers(n: usize, mut seed: i64) -> Vec<f64> {
    let mut a = Vec::new();
    for _ in 0..n {
        seed = next(seed);
        a.push((seed % 1000003) as f64);
    }
    a
}

struct Record {
    id: f64,
    score: f64,
    name: String,
}

pub fn main() -> f64 {
    let mut checksum = 0.0;
    for round in 0..black_box(2) {
        let a = numbers(black_box(200000), 12345 + round);
        let mut up = a.clone();
        up.sort_by(|p, q| p.total_cmp(q));
        let mut down = a.clone();
        down.sort_by(|p, q| q.total_cmp(p));
        // The default order compares the numbers' texts: each made once, as an engine makes it.
        let mut text = a.clone();
        text.sort_by_cached_key(|x| x.to_string());
        checksum += up[0] + up[up.len() - 1] + down[1] + text[2] + text[text.len() - 2];
        let mut records: Vec<Record> = Vec::new();
        for i in 0..30000 {
            records.push(Record { id: i as f64, score: a[i] % 5000.0, name: format!("n{}", a[i]) });
        }
        records.sort_by(|x, y| x.score.total_cmp(&y.score).then(y.id.total_cmp(&x.id)));
        checksum += records[0].id + records[records.len() - 1].id;
        let mut names: Vec<String> = records.iter().map(|r| r.name.clone()).collect();
        names.sort();
        checksum += (names[0].len() + names[names.len() - 1].len()) as f64 + names[7][1..].parse::<f64>().unwrap();
    }
    checksum
}
