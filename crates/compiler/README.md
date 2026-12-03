# tsundere-compiler

> Internal to [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library: published only because it needs this crate. No stability: anything here may change in any release. Use `tsundere-vm`.

The engine's compiler: TypeScript or JavaScript, parsed by SWC, to the register bytecode of
`tsundere-core`, with the scope analysis, the declared types (`f64`, `i32`, struct classes, dense
arrays) and their checks, and a bundler's tree with its table of declared types.

How it is built and why: the repository's [ARCHITECTURE.md](https://github.com/letary/tsundere/blob/main/ARCHITECTURE.md).
Nightly Rust only (the repository's `rust-toolchain.toml`).
