//! Runs a program with the library: `cargo run --release -p tsundere-vm --example run -- app.tsb`.
//! Built with `--no-default-features` it runs bytecode files only and links no compiler.

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: run <file>");
        std::process::exit(2);
    };
    let code = std::fs::read(&path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(2);
    });
    if let Err(e) = tsundere_vm::run(&code, &path) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
