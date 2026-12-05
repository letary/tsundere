//! tsundere-core: values, heap objects, bytecode and the interpreter. See the repository's docs/.
//!
//! Internal to `tsundere-vm`, the tsundere engine's library: published only because it needs
//! this crate. No stability: anything here may change in any release. Use `tsundere-vm`.
//! Nightly Rust only: `nightly-2026-11-18` (`build.rs` names it to a build on any other compiler).

// The tail-call dispatcher (interp/tail.rs) and its calling convention: only when it is built, so
// that the loop-dispatch build depends on neither incomplete feature.
#![cfg_attr(not(feature = "loop-dispatch"), feature(explicit_tail_calls))]
#![cfg_attr(not(feature = "loop-dispatch"), feature(rust_preserve_none_cc))]
// `Handle`'s niche (native.rs).
#![feature(pattern_types)]
// `Value` is neither `Send` nor `Sync` (value.rs).
#![feature(negative_impls)]
#![allow(incomplete_features)]

mod bigint;
pub mod build;
pub mod bytecode;
mod closing;
mod context;
mod dense;
mod descriptor;
pub mod dis;
pub mod error;
pub mod func;
#[cfg(feature = "fuzz")]
pub mod fuzz;
pub mod gc;
pub mod host;
pub mod imports;
pub mod interp;
mod js;
pub mod native;
pub mod number;
pub mod object;
pub mod opcode;
mod own;
#[cfg(feature = "profile")]
pub mod profile;
mod property;
mod proxy;
mod realm;
pub mod rt;
pub mod shape;
pub mod string;
pub mod structs;
pub mod typedarray;
pub mod trace;
pub mod value;
pub mod verify;
pub mod vm;
mod weak;

pub use value::Value;
pub use trace::{Pos, Source};

/// Every array, typed array and string is shorter than this (2^31 - 2^16): growing an array past
/// it is a RangeError (`object::Grow`), a buffer is at most `typedarray::MAX_BYTES`, a string at
/// most `string::MAX_LEN`. So a loop counter tested against a `length` steps by up to 2^16
/// without leaving the int32 range (the compiler's counter proof).
pub const MAX_LENGTH: u32 = (1 << 31) - (1 << 16);
pub use vm::{Handler, Module, Proto, Sig, SlotTy, Ty, Vm};
