//! The library runs what this engine made and nothing else: a file of another version is refused
//! before anything of it runs, as is one the verifier rejects.

use tsundere_vm::{Error, file};

#[test]
fn a_file_of_another_version_is_refused_before_it_runs() {
    let good = tsundere_vm::compile("print(1)", "app.js").unwrap();
    assert!(file::fits(&good) && file::verify(&good).is_ok());
    assert_eq!(tsundere_vm::run(&good, "app.js"), Ok(()));
    // The format's version is the word after the magic.
    let mut other = good.clone();
    other[4..8].copy_from_slice(&(file::VERSION + 1).to_le_bytes());
    assert!(file::is_bytecode(&other) && !file::fits(&other));
    for r in [file::verify(&other), tsundere_vm::run(&other, "app.js")] {
        assert!(matches!(&r, Err(Error::Load(m)) if m.contains("another version")), "{r:?}");
    }
    // A cut file: the reader refuses it.
    let cut = &good[..good.len() - 3];
    assert!(matches!(tsundere_vm::run(cut, "app.js"), Err(Error::Load(_))));
    // What the program throws is its own error, not the engine's.
    assert_eq!(tsundere_vm::run(b"throw 7", "app.js"), Err(Error::Uncaught("7".into())));
    assert!(matches!(tsundere_vm::run(b"let x = ;", "app.js"), Err(Error::Compile(m)) if m.starts_with("app.js:1:9:")));
}
