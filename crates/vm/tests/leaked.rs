//! An engine for the rest of the process (`Engine::leak`): its contexts are `'static`, so a
//! native function keeps them and makes, runs and drops contexts from inside JS: a launcher that
//! swaps projects. A process of its own (the engine is never dropped, so no other test could make
//! one), one test.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tsundere_vm::{Context, Engine, Value};

/// Sets its flag when dropped: a host value whose drop is seen from outside.
struct Flag(Rc<Cell<bool>>);

impl Drop for Flag {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

/// What a launcher's native function does: a context made for the project, its program run there,
/// the context the call came from (whose JS is running below) dropped by the host's swap.
#[test]
fn a_native_function_makes_runs_and_drops_contexts() {
    let engine: &'static Engine = Engine::new().unwrap().leak();
    // (e) The first context, handed out whenever the host first asks: the VM made it with the
    // engine, and nothing of it changes until then.
    let shell = engine.context();
    let world: Rc<RefCell<Option<Context<'static>>>> = Rc::new(RefCell::new(Some(engine.context())));
    let (old_freed, scratch_freed) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    let program = tsundere_vm::compile("globalThis.started = (globalThis.started || 0) + 1; globalThis.who = 'project';", "project.js").unwrap();
    {
        let w = world.borrow();
        let old = w.as_ref().unwrap();
        let flag = old.class::<Flag>("Flag");
        old.global().set(old, "flag", flag.wrap(old, Flag(old_freed.clone()))).unwrap();
        let launch = {
            let world = world.clone();
            let (old_freed, scratch) = (old_freed.clone(), scratch_freed.clone());
            old.function_untyped("launch", 0, move |ctx, _, _| {
                // (a) A context made inside a native function, while JS runs in another.
                let project = engine.context();
                assert_ne!(project.id(), ctx.id());
                // (b) A program run there, and a function called there; then back here.
                project.run(&program)?;
                project.eval("globalThis.add = (a, b) => a + b;", "add.js").map_err(|e| e.into_value(&project))?;
                let add = project.global().get(&project, "add")?;
                assert_eq!(add.call(&project, &Value::undefined(), &[2.into(), 3.into()])?.as_number(), Some(5.0));
                assert!(!ctx.global().has(ctx, "who")?, "the running context's globals are its own");
                // (c) A context made and dropped here: freed when the host's call returns.
                let tmp = engine.context();
                let flag = tmp.class::<Flag>("Flag").wrap(&tmp, Flag(scratch.clone()));
                tmp.global().set(&tmp, "flag", flag)?;
                drop(tmp);
                assert!(!scratch.get());
                // (d) The context whose JS called this, dropped by the swap: freed when the host's
                // call returns too; until then it runs on.
                let old = world.borrow_mut().replace(project);
                drop(old);
                assert!(!old_freed.get());
                // (f) Dropped, it is no longer live, though its JS still runs below: the host's
                // call of one of its functions is a late call, not run.
                assert!(!ctx.is_live(ctx.id()));
                let go = ctx.global().get(ctx, "go")?;
                assert!(go.call(ctx, &Value::undefined(), &[]).unwrap_err().context_freed());
                ctx.eval("globalThis.after = 'still here';", "after.js").map_err(|e| e.into_value(ctx))?;
                Ok(Value::undefined())
            })
        };
        old.global().set(old, "launch", launch).unwrap();
        old.eval("globalThis.go = () => { launch(); return after + ', ' + typeof who; };", "go.js").unwrap();
    }
    // An event the host delivers to the old world, through a native function of that world (a
    // function JS of a world calls runs in its caller's context: the world's own JS runs in it
    // when a call enters it).
    let start = {
        let w = world.borrow();
        let old = w.as_ref().unwrap();
        old.function_untyped("start", 0, |ctx, _, _| {
            let go = ctx.global().get(ctx, "go")?;
            go.call(ctx, &Value::undefined(), &[]).map_err(Value::from)
        })
    };
    // The host's call: JS of the old world runs and swaps it out from below.
    let r = start.call(&shell, &Value::undefined(), &[]).unwrap();
    assert_eq!(r.to_string(&shell).unwrap(), "still here, undefined");
    // It returned: the dropped contexts are freed, their globals (and the flags) with them.
    assert!(old_freed.get() && scratch_freed.get());
    // A function of the freed world still runs: its global object is gone (undefined).
    let e = start.call(&shell, &Value::undefined(), &[]).unwrap_err();
    assert!(e.to_string().starts_with("TypeError"), "{e}");
    // The new world runs on.
    let w = world.borrow();
    let project = w.as_ref().unwrap();
    project.eval("globalThis.started += 1;", "again.js").unwrap();
    assert_eq!(project.global().get(project, "started").unwrap().as_number(), Some(2.0));
}
