# tsundere-regexp

> Internal to [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library: published only because it needs this crate. No stability: anything here may change in any release. Use `tsundere-vm`.

ECMAScript's regular expressions (ECMA-262 22.2, with Annex B's syntax without `u` / `v`) for
the engine's `RegExp`: a pattern parsed, compiled to the instructions of a backtracking machine
and run on a subject's Latin-1 bytes or UTF-16 units as they are. It knows nothing of the VM.

Nightly Rust only (the repository's `rust-toolchain.toml`).
