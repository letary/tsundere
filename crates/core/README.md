# tsundere-core

> Internal to [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library: published only because it needs this crate. No stability: anything here may change in any release. Use `tsundere-vm`.

The engine's core: NaN-boxed values, reference counting with a cycle collector, atoms,
objects with shapes and inline caches, the register bytecode and its interpreter, the bytecode
file (`bytecode.rs`) and the verifier every module passes before it runs (`verify.rs`), and the
native contract the builtins are written against (`native.rs`).

How it is built and why: the repository's [ARCHITECTURE.md](https://github.com/letary/tsundere/blob/main/ARCHITECTURE.md).
Nightly Rust only (the repository's `rust-toolchain.toml`).
