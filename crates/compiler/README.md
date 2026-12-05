# tsundere-compiler

> An implementation detail of [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library, published only because it needs this crate: no stability, use `tsundere-vm`.
> Nightly Rust only: `nightly-2026-11-18` (a `rust-toolchain.toml` in your project: [why](https://docs.rs/tsundere-vm)).

The engine's compiler: TypeScript or JavaScript, parsed by SWC, to the register bytecode of
`tsundere-core`, with the scope analysis, the declared types (`f64`, `i32`, struct classes, dense
arrays) and their checks, and a bundler's tree with its table of declared types.

How it is built and why: the repository's [docs/](https://github.com/letary/tsundere/tree/main/docs); the declared types are [docs/language.md](https://github.com/letary/tsundere/blob/main/docs/language.md).
