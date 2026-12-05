# tsundere-regexp

> An implementation detail of [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library, published only because it needs this crate: no stability, use `tsundere-vm`.
> Nightly Rust only: `nightly-2026-11-18` (a `rust-toolchain.toml` in your project: [why](https://docs.rs/tsundere-vm)).

ECMAScript's regular expressions (ECMA-262 22.2, with Annex B's syntax without `u` / `v`) for
the engine's `RegExp`: a pattern parsed, compiled to the instructions of a backtracking machine
and run on a subject's Latin-1 bytes or UTF-16 units as they are. It knows nothing of the VM.

