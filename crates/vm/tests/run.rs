//! The library runs what this engine made and nothing else: a file of another version is refused
//! before anything of it runs, as is one the verifier rejects.

use tsundere_vm::{Engine, Error, Program, file};

#[test]
fn a_file_of_another_version_is_refused_before_it_runs() {
    let good = tsundere_vm::compile("globalThis.ran = 1", "app.js").unwrap().to_bytes();
    assert!(file::fits(&good) && file::verify(&good).is_ok());
    // The format's version is the word after the magic.
    let mut other = good.clone();
    other[4..8].copy_from_slice(&(file::VERSION + 1).to_le_bytes());
    assert!(file::is_bytecode(&other) && !file::fits(&other));
    for r in [file::verify(&other), Program::from_bytes(&other).map(drop)] {
        assert!(matches!(&r, Err(Error::Load(m)) if m.contains("another version")), "{r:?}");
    }
    // A cut file: the reader refuses it.
    let cut = &good[..good.len() - 3];
    assert!(matches!(Program::from_bytes(cut), Err(Error::Load(_))));
    // The good one runs.
    let engine = Engine::new().unwrap();
    let ctx = engine.context();
    ctx.run(&Program::from_bytes(&good).unwrap()).unwrap();
    assert_eq!(ctx.global().get(&ctx, "ran").unwrap().as_number(), Some(1.0));
    // What the program throws is its own error, not the engine's.
    let e = ctx.eval("throw 7", "app.js").unwrap_err();
    assert!(matches!(&e, Error::Thrown(x) if x.value().as_number() == Some(7.0) && x.message() == "7"), "{e:?}");
    assert_eq!(e.to_string(), "Uncaught 7");
    assert!(matches!(ctx.eval("let x = ;", "app.js"), Err(Error::Compile(m)) if m.starts_with("app.js:1:9:")));
}
