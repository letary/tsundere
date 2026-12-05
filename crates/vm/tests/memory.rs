//! A size a program chooses that the system refuses is the program's RangeError, never the end of
//! the host's process: a buffer, an array's elements, a string built or joined. The test's global
//! allocator refuses every request over 64 MB, as a system without the memory would; the engine
//! runs on after each refusal, and with the core's `stats` feature dropping it leaves no cell
//! live.

use std::alloc::{GlobalAlloc, Layout, System};
use tsundere_vm::{Context, Engine};

/// The largest request the allocator gives.
const LIMIT: usize = 64 << 20;

struct Refusing;

// SAFETY: every request is the system's, or refused with null as `GlobalAlloc` allows.
unsafe impl GlobalAlloc for Refusing {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.size() > LIMIT { core::ptr::null_mut() } else { unsafe { System.alloc(l) } }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if l.size() > LIMIT { core::ptr::null_mut() } else { unsafe { System.alloc_zeroed(l) } }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        if new > LIMIT { core::ptr::null_mut() } else { unsafe { System.realloc(p, l, new) } }
    }
}

#[global_allocator]
static ALLOCATOR: Refusing = Refusing;

/// What `source` let out, or what it left in the global `r`.
fn outcome(ctx: &Context<'_>, source: &str) -> Result<String, String> {
    match ctx.eval(source, "app.js") {
        Ok(_) => Ok(ctx.global().get(ctx, "r").unwrap().to_string(ctx).unwrap()),
        Err(e) => Err(e.to_string()),
    }
}

#[test]
fn a_size_the_system_refuses_is_a_range_error() {
    let engine = Engine::new().unwrap();
    {
        let ctx = engine.context();
        let refused = [
            // 128 MB of bytes, zeroed.
            ("new ArrayBuffer(128 * 1024 * 1024)", "Uncaught RangeError: Array buffer allocation failed"),
            ("new Float64Array(16 * 1024 * 1024)", "Uncaught RangeError: Array buffer allocation failed"),
            // An array's elements grown past 8 M values (64 MB): the array as it was.
            (
                "const a = (globalThis.a = []); try { for (let i = 0; ; i++) a.push(i); } catch (e) { globalThis.kept = a.length; throw e; }",
                "Uncaught RangeError: Array allocation failed: out of memory",
            ),
            // A string built past 64 MB of units.
            ("'ab'.repeat(40 * 1024 * 1024)", "Uncaught RangeError: Invalid string length"),
            ("Array(8).fill('x'.repeat(10 * 1024 * 1024)).join('')", "Uncaught RangeError: Invalid string length"),
        ];
        for (source, error) in refused {
            assert_eq!(outcome(&ctx, source), Err(error.to_string()), "{source}");
            assert_eq!(outcome(&ctx, "globalThis.r = new Uint8Array(1024).length + [1, 2].join();"), Ok("10241,2".to_string()));
        }
        // The array kept every element it had room for, and works on.
        assert_eq!(outcome(&ctx, "globalThis.r = kept > 1000000 && kept === a.length && a[kept - 1] === kept - 1;"), Ok("true".to_string()));
        assert_eq!(outcome(&ctx, "a.length = 0; a.push(1); globalThis.r = a.join();"), Ok("1".to_string()));
        // Joined in one go: a block of its own, which the heap takes from the system allocator on
        // Windows (refused here) and from `mmap` elsewhere (given).
        let joined = outcome(&ctx, "const s = 'x'.repeat(40 * 1024 * 1024); globalThis.r = (s + s).length;");
        if cfg!(unix) {
            assert_eq!(joined, Ok((80 << 20).to_string()));
        } else {
            assert_eq!(joined, Err("Uncaught RangeError: Invalid string length".to_string()));
        }
        // Caught, the program goes on.
        assert_eq!(outcome(&ctx, "try { new ArrayBuffer(2 ** 30); } catch (e) { globalThis.r = e.name; }"), Ok("RangeError".to_string()));
    }
    drop(engine);
    let (allocated, freed) = tsundere_core::rt::cell_counts();
    assert_eq!(allocated, freed, "cells left live after the engine was dropped");
}
