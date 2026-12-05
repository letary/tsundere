# tsundere-core

> An implementation detail of [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library, published only because it needs this crate: no stability, use `tsundere-vm`.
> Nightly Rust only: `nightly-2026-11-18` (a `rust-toolchain.toml` in your project: [why](https://docs.rs/tsundere-vm)).

The engine's core: NaN-boxed values, reference counting with a cycle collector, atoms,
objects with shapes and inline caches, the register bytecode and its interpreter, the bytecode
file (`bytecode.rs`) and the verifier every module passes before it runs (`verify.rs`), and the
native contract the builtins are written against (`native.rs`).

How it is built and why: the repository's [docs/](https://github.com/letary/tsundere/tree/main/docs) (values, objects, bytecode, the interpreter).
