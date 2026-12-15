//! tsundere-compiler: TypeScript source -> bytecode module.
//!
//! Internal to `tsundere-vm`, the tsundere engine's library: published only because it needs
//! this crate. No stability: anything here may change in any release. Use `tsundere-vm`.
//! Nightly Rust only: `nightly-2026-11-18`.

mod compile;

pub use compile::{
    Checked, Hint, HostElem, HostFunction, HostImports, HostParam, HostSignature, HostType, Implied, NumType, RealNames, Signature, TableReport, Target, TargetKind, TypeTable, TypedArray, check, compile, compile_host, compile_tree,
    parse,
};

/// The bytecode file of a script (`tsundere_core::bytecode`): the line comments it starts with are
/// the file's preamble, the rest is compiled, and the file's positions are the script's. `Err`
/// is the message, a compile error's as `<name>:<line>:<column>: <what>` with the script's line.
pub fn bytecode(src: &str, name: &str, globals: &[&str]) -> Result<Vec<u8>, String> {
    let (head, rest) = tsundere_core::bytecode::split(src);
    let module = compile(rest, name, globals).map_err(|e| at_line(e.to_string(), name, head))?;
    let bytes = tsundere_core::bytecode::write(&module, globals.len(), true)?;
    Ok(tsundere_core::bytecode::with_preamble(&bytes, head).expect("a file the writer made"))
}

/// The bytecode file of a bundler's tree (`compile_tree`, with its declared types and what it
/// declares of the host's functions), with no preamble: its positions are the files' the tree came
/// from, whatever header a caller puts in. `debug`: with the debug section (positions, sources,
/// real names).
pub fn bytecode_tree(
    module: &swc_ecma_ast::Module,
    cm: &swc_common::sync::Lrc<swc_common::SourceMap>,
    globals: &[&str],
    names: &RealNames,
    types: &TypeTable,
    host: &HostImports,
    debug: bool,
) -> Result<(Vec<u8>, TableReport), String> {
    let (module, used) = compile_tree(module, cm, globals, names, types, host)?;
    Ok((tsundere_core::bytecode::write(&module, globals.len(), debug)?, used))
}

/// A compile error of a script's rest with the line it has in the whole script.
fn at_line(message: String, name: &str, head: &str) -> String {
    let lines = head.bytes().filter(|b| *b == b'\n').count();
    let moved = message.strip_prefix(name).and_then(|m| m.strip_prefix(':')).and_then(|m| {
        let (line, rest) = m.split_once(':')?;
        Some(format!("{name}:{}:{rest}", line.parse::<usize>().ok()? + lines))
    });
    moved.unwrap_or(message)
}
