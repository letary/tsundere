//! The packed format's decoder and encoder (`codec.rs`: an example of use, not an API of the
//! engine), measured end to end on a list of 1,000 objects of one shape (two numbers, a string,
//! a boolean): packed bytes to JS through one build, against the same made container by container
//! (`object_of`, `array_of`, `string`); JS to packed bytes through one walk. Each in ns, the best
//! of interleaved rounds. `cargo run --release -p tsundere-vm --example packed`.

mod codec;

use std::hint::black_box;
use std::time::Instant;
use tsundere_vm::Engine;

/// The best time per run of each of `fs`, in ns: `rounds` rounds, each running every one `n`
/// times in turn, so that what else the machine does falls on all of them alike.
fn race(rounds: usize, n: usize, fs: &mut [&mut dyn FnMut()]) -> Vec<f64> {
    let mut best = vec![f64::MAX; fs.len()];
    for _ in 0..rounds {
        for (i, f) in fs.iter_mut().enumerate() {
            let t = Instant::now();
            for _ in 0..n {
                f();
            }
            best[i] = best[i].min(t.elapsed().as_nanos() as f64 / n as f64);
        }
    }
    best
}

fn main() {
    let engine = Engine::new().unwrap();
    let ctx = engine.context();
    ctx.eval("globalThis.list = Array.from({ length: 1000 }, (_, i) => ({ id: i, x: i * 0.25 + 0.1, name: 'item-' + i, on: i % 3 == 0 }));", "list.js").unwrap();
    let list = ctx.global().get(&ctx, "list").unwrap();
    let mut bytes = Vec::new();
    codec::encode(&ctx, &list, &mut bytes).unwrap();
    let mut names = Vec::new();
    let json = list.to_json(&ctx).unwrap();
    assert_eq!(codec::decode(&ctx, &bytes, &mut names).unwrap().to_json(&ctx).unwrap(), json);
    assert_eq!(codec::decode_by_containers(&ctx, &bytes, &mut names).unwrap().to_json(&ctx).unwrap(), json);
    let values = 1 + 1000 * 5;
    println!("a list of 1,000 objects of 4 properties: {values} values, {} packed bytes", bytes.len());
    let mut out = Vec::with_capacity(bytes.len());
    let mut other = Vec::new();
    let t = race(
        7,
        200,
        &mut [
            &mut || {
                black_box(codec::decode(&ctx, &bytes, &mut names).unwrap());
            },
            &mut || {
                black_box(codec::decode_by_containers(&ctx, &bytes, &mut other).unwrap());
            },
            &mut || {
                out.clear();
                codec::encode(&ctx, &list, &mut out).unwrap();
                black_box(&out);
            },
            &mut || {
                list.walk(&ctx, |x| {
                    black_box(x);
                    Ok::<(), ()>(())
                })
                .unwrap();
            },
        ],
    );
    let rows = [
        ("packed -> JS, one build", t[0]),
        ("packed -> JS, a call per container (object_of, array_of)", t[1]),
        ("JS -> packed, one walk", t[2]),
        ("  of which the walk alone (a visitor that keeps nothing)", t[3]),
    ];
    for (what, ns) in rows {
        println!("{what:<58} {:>9.0} ns  {:>6.1} ns a value", ns, ns / values as f64);
    }
}
