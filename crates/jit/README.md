# tsundere-jit

> An implementation detail of [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library, published only because it needs this crate: no stability, use `tsundere-vm`.
> Nightly Rust only: `nightly-2026-11-18` (a `rust-toolchain.toml` in your project: [why](https://docs.rs/tsundere-vm)).

The engine's JIT: the functions with typed code (declared or inferred `f64` / `i32`, struct fields,
dense and typed arrays) compiled to machine code with Cranelift, a fast-forward of the interpreter
that runs what it does not compile itself through the interpreter's own handlers and leaves to it
only at a return, an exception or the few instructions no handler can run alone.
`tsundere-vm`'s and `tsundere-capi`'s `dere` feature installs it.

How it is built and why: the repository's [ARCHITECTURE.md](https://github.com/letary/tsundere/blob/main/ARCHITECTURE.md), "JIT".
