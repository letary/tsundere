# tsundere-builtins

> An implementation detail of [`tsundere-vm`](https://crates.io/crates/tsundere-vm), the tsundere engine's library, published only because it needs this crate: no stability, use `tsundere-vm`.
> Nightly Rust only: `nightly-2026-11-18` (a `rust-toolchain.toml` in your project: [why](https://docs.rs/tsundere-vm)).

The engine's builtins (`Object`, `Array`, `String`, `Promise`, `RegExp`, `Map`, typed arrays,
`JSON`, `Math`, `Date`, ...): safe Rust (`#![forbid(unsafe_code)]`) written against the VM's native
contract, `tsundere_core::native`, and nothing else. Where they knowingly differ from node, and how
to write one: the repository's [crates/builtins/README.md](https://github.com/letary/tsundere/blob/main/crates/builtins/README.md).
