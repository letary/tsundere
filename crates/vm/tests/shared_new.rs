//! The shared engine (`Engine::shared`) beside an engine the host makes itself (`Engine::new`):
//! one at a time either way. A process of its own, one test: the order matters.

use tsundere_vm::{Engine, Error};

#[test]
fn the_shared_engine_and_an_engine_of_the_hosts_own() {
    // The host's own engine first: the shared one is not made while it lives, on this thread or
    // another, and its making is not left half done.
    let own = Engine::new().unwrap();
    assert!(matches!(Engine::shared(|_| ()), Err(Error::EngineExists)));
    assert!(std::thread::spawn(|| matches!(Engine::shared(|_| ()), Err(Error::EngineExists))).join().unwrap());
    own.context().eval("globalThis.a = 1;", "own.js").unwrap();
    drop(own);
    // Gone: the shared engine is made now, and kept; `Engine::new` fails from here on.
    Engine::shared(|engine| engine.context().eval("globalThis.b = 2;", "shared.js").map(drop).unwrap()).unwrap();
    assert!(matches!(Engine::new(), Err(Error::EngineExists)));
    assert!(std::thread::spawn(|| matches!(Engine::new(), Err(Error::EngineExists))).join().unwrap());
    // A thread that compiles while another holds a turn waits for the turn, not for good.
    let (go, wait) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        Engine::shared(|engine| {
            let ctx = engine.context();
            go.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            ctx.eval("globalThis.c = 3;", "c.js").map(drop).unwrap();
        })
        .unwrap()
    });
    wait.recv().unwrap();
    let program = tsundere_vm::compile("globalThis.d = 4;", "d.js").unwrap();
    holder.join().unwrap();
    Engine::shared(|engine| engine.context().run(&program).map(drop).unwrap()).unwrap();
}
