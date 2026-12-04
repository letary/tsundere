//! The embedding API and the typed arrays of BigInts: `TypedArrayKind::BigInt64` and `BigUint64`
//! made from the host's bytes and read back (`typed_array_kind`, `with_bytes`, `raw_bytes`), an
//! external one over the host's memory, and what the element readers give for them (BigInts from
//! `elements`, ToNumber's TypeError from `read_numbers`). One test: one engine in the process.

use tsundere_vm::{Engine, TypedArrayKind};

#[test]
fn bigint_views_from_and_to_the_host() {
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let words: Vec<u8> = [-2i64, i64::MAX, 7].iter().flat_map(|w| w.to_ne_bytes()).collect();
        let t = ctx.typed_array(TypedArrayKind::BigInt64, &words).unwrap();
        assert!(ctx.typed_array(TypedArrayKind::BigUint64, &words[..12]).is_err(), "not a whole number of elements");
        assert_eq!(t.typed_array_kind(), Some(TypedArrayKind::BigInt64));
        assert_eq!(t.with_bytes(|b| b.to_vec()), Some(words.clone()));
        let (p, n) = t.raw_bytes().unwrap();
        assert_eq!(n, 24);
        ctx.global().set(&ctx, "t", &t).unwrap();
        ctx.eval("globalThis.seen = t[0] + ',' + t[1] + ',' + typeof t[2] + ',' + (t instanceof BigInt64Array);", "seen.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "seen").unwrap().to_string(&ctx).unwrap(), "-2,9223372036854775807,bigint,true");
        // A store from JS is the low 64 bits, where the host's pointer sees it.
        ctx.eval("t[2] = 2n ** 64n - 3n;", "store.js").unwrap();
        // SAFETY: `t` holds the array; no JS runs and no view is lent while the slice lives.
        let third = unsafe { i64::from_ne_bytes(core::slice::from_raw_parts(p.add(16), 8).try_into().unwrap()) };
        assert_eq!(third, -3);
        // The readers of elements: BigInts as they are; no numbers.
        let elems = t.elements(&ctx).unwrap();
        assert!(elems.iter().all(|v| v.is_bigint()));
        assert_eq!(elems[1].as_bigint_f64(), Some(9223372036854775807.0));
        assert!(t.read_numbers(&ctx, &mut [0.0; 3]).is_err(), "ToNumber of a BigInt is the TypeError");
        // Made by JS: the other kind, its bytes the host's to read.
        ctx.eval("globalThis.u = new BigUint64Array([1n, 2n ** 64n - 1n]);", "u.js").unwrap();
        let u = ctx.global().get(&ctx, "u").unwrap();
        assert_eq!(u.typed_array_kind(), Some(TypedArrayKind::BigUint64));
        assert_eq!(u.with_bytes(|b| b.chunks(8).map(|c| u64::from_ne_bytes(c.try_into().unwrap())).collect::<Vec<_>>()), Some(vec![1, u64::MAX]));
        // Over the host's memory.
        let mut memory = [5u64, 6];
        // SAFETY: `memory` outlives the engine and is touched only through it until released.
        let ext = unsafe { ctx.typed_array_external(TypedArrayKind::BigUint64, memory.as_mut_ptr() as *mut u8, 16, || ()) }.unwrap();
        ctx.global().set(&ctx, "ext", &ext).unwrap();
        ctx.eval("ext[1] = -1n; globalThis.sum = String(ext[0] + ext[1]);", "ext.js").unwrap();
        assert_eq!(ctx.global().get(&ctx, "sum").unwrap().to_string(&ctx).unwrap(), "18446744073709551620");
        assert_eq!(ext.raw_bytes().map(|(p, n)| (p as usize, n)), Some((memory.as_ptr() as usize, 16)));
        drop(ext);
        drop(u);
        ctx.eval("delete globalThis.ext; delete globalThis.t; delete globalThis.u;", "drop.js").unwrap();
        engine.collect();
        assert_eq!(memory, [5, u64::MAX]);
    }
    drop(engine);
}
