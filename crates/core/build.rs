//! The compiler's check, before anything of the engine is compiled. The engine builds on nightly
//! Rust only (it uses unstable features, guaranteed tail calls for the interpreter's dispatch among
//! them), and the `rust-toolchain.toml` of a dependency does not choose the compiler of the project
//! that depends on it: without this check a build on stable Rust ends in a wall of errors about
//! `#![feature]`, with it in one message that says what to do. Every other crate of the engine
//! depends on this one, so its message comes first.
//!
//! The compiler is the one cargo gives build scripts (`RUSTC`), asked for its version (`rustc
//! -vV`): its channel (a release that ends in `-nightly` or `-dev`) and its commit date. A
//! compiler that cannot be asked, or answers what this does not read, is let through: the
//! compile then says what it says.
//!
//! It also picks the interpreter's dispatcher for the target (`dispatch`), and hands the crate its
//! optimisation level (`made::OPT_LEVEL`).

use std::process::Command;

/// The nightly the engine is built and tested with: the repository's `rust-toolchain.toml`.
const PINNED: &str = "nightly-2026-11-18";
/// Its commit date as `rustc -vV` reports it (a nightly is built from the day before's commits).
const PINNED_DATE: &str = "2026-11-17";
/// The newest nightly known to build the engine and pass its tests, by its commit date
/// (nightly-2026-12-04): a nightly newer than the pinned one is taken with a warning, which says
/// whether it is this one or older (known to work) or newer still (not checked; nothing is known
/// to break it). Moved when a newer nightly is checked.
const CHECKED_DATE: &str = "2026-12-03";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    dispatch();
    // The profile's level (cargo sets OPT_LEVEL for build scripts): what `tsundere_vm::info` says.
    println!("cargo::rustc-env=TSUN_OPT_LEVEL={}", std::env::var("OPT_LEVEL").unwrap_or_default());
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let Ok(out) = Command::new(&rustc).arg("-vV").output() else { return };
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)).map(str::trim);
    let (Some(release), Some(date)) = (field("release:"), field("commit-date:")) else { return };
    let nightly = release.ends_with("-nightly") || release.ends_with("-dev");
    let this = format!("rustc {release} ({date})");
    let pin = format!(
        "Pin it in a rust-toolchain.toml beside your Cargo.toml (a dependency's own does not apply \
         to your build):\n    [toolchain]\n    channel = \"{PINNED}\""
    );
    if !nightly {
        fail(&format!(
            "tsundere needs nightly Rust ({PINNED}): it uses features stable Rust does not have \
             yet, guaranteed tail calls among them. This compiler is {this}.\n{pin}"
        ));
    } else if date < PINNED_DATE {
        fail(&format!(
            "tsundere needs nightly Rust no older than {PINNED}: the unstable features it uses \
             changed before then. This compiler is {this}.\n{pin}"
        ));
    } else if date > PINNED_DATE {
        // Shown in a build of the engine's own workspace (cargo prints the warnings of a
        // dependency's build script with `-vv` only).
        let tested = if date <= CHECKED_DATE { "known to build it too" } else { "newer than any it was checked with" };
        println!("cargo::warning=tsundere is built and tested with {PINNED}; this compiler, {this}, is {tested}");
    }
}

/// The interpreter's dispatcher (`interp/tail.rs` or the loop of `interp/mod.rs`): `tail_dispatch`
/// where the target has the preserve-none convention the tail calls carry their state in (x86-64
/// and AArch64), unless the `loop-dispatch` feature asks for the loop. Elsewhere (32-bit ARM, x86)
/// the tail calls still compile, but in the C convention: the fifth argument goes through the
/// stack and every handler saves and restores the callee-saved registers, so the loop is taken.
fn dispatch() {
    println!("cargo::rustc-check-cfg=cfg(tail_dispatch)");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let looped = std::env::var_os("CARGO_FEATURE_LOOP_DISPATCH").is_some();
    if !looped && matches!(arch.as_str(), "x86_64" | "aarch64") {
        println!("cargo::rustc-cfg=tail_dispatch");
    }
}

/// Fails the build with `message`, as the first thing the user sees: cargo prints each of a build
/// script's `cargo::error` lines as an error (and none of the script's paths or output, which a
/// failed script's exit status would show), then fails the build.
fn fail(message: &str) -> ! {
    for line in message.lines() {
        println!("cargo::error={line}");
    }
    std::process::exit(0)
}
