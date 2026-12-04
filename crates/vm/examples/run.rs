//! Runs a program with the library: `cargo run --release -p tsundere-vm --example run -- app.tsb`.
//! Built with `--no-default-features` it runs bytecode files only and links no compiler.

use tsundere_vm::{Engine, Program};

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: run <file>");
        std::process::exit(2);
    };
    let code = std::fs::read(&path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(2);
    });
    if let Err(e) = run(&code, &path) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// The program's top-level code, then its jobs (promise reactions) until none waits.
fn run(code: &[u8], path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let engine = Engine::new()?;
    let ctx = engine.context();
    if tsundere_vm::file::is_bytecode(code) {
        ctx.run(&Program::from_bytes(code)?)?;
    } else {
        #[cfg(feature = "compiler")]
        ctx.eval(&String::from_utf8_lossy(code), path)?;
        #[cfg(not(feature = "compiler"))]
        return Err(format!("{path}: not a bytecode file, and this build has no compiler").into());
    }
    ctx.run_jobs()?;
    Ok(())
}
