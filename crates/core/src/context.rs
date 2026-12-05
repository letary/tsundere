//! Contexts: several programs in one VM, each with its own global object and its own builtins.
//!
//! A host that swaps projects (a launcher that starts an app, a reload) gives each one a fresh
//! context: what one program does to `Array.prototype` or to the global object, the next does not
//! see. A context is the realm's objects made once more (`realm::init`): the prototypes, the
//! global bindings, the shapes that hang off them. The heap, the atoms, the symbols and the
//! register stack are the VM's, shared: a value of one context can be handed to another.
//!
//! **One context is current.** The realm's state is a static (`realm::STATE`) the interpreter
//! and the builtins read with no indirection, with three pointers of the runtime beside it
//! (`Runtime::object_proto`, `function_shape`, `array_shape`). Making another context current
//! exchanges those with the copy the VM keeps (`Vm::switch`): some forty words, paid where a run
//! enters another context than the last one (below), never by a call from JS to JS. What the host
//! asks for in a context (an object, a function, source evaluated) is made with that context's
//! prototypes: `Vm::enter_in`, which every door of both APIs goes through.
//!
//! **Calls.** A function belongs to the context its module was loaded in (the word in front of its
//! constants, `vm::context_of_k`), and:
//!
//! - it reads that context's globals, whoever calls it and whichever context is current: its
//!   module's slots (the realm's bindings, its top-level declarations) are its own, and so is the
//!   global object a bare name the compiler found no binding for is looked up on (`GetGlobal`),
//!   its `typeof` too; its literals' shapes were fixed when its module was loaded;
//! - it **runs** in that context, current while it runs and the one before put back after it,
//!   returned or thrown, where a run is entered from outside JS: the host calls or constructs it,
//!   or one of the host's operations runs it as a getter, a setter or a conversion (`host_call`,
//!   `Vm::run_from_host`); a generator or an async function resumes
//!   (`interp::generator::resume`); a job runs, in the context of the code that queued it
//!   (`Vm::run_job`);
//! - a call from JS keeps the caller's context current, directly or through a builtin (a callback
//!   of `map`, a reaction a job calls): what the builtins make while the function runs (an array,
//!   a closure, an error the VM raises) is the caller's. The difference from JS that is left,
//!   where a function always carries its realm: the test on every call costs about five
//!   instructions of an interpreted call (2% of `fib`) and four of a compiled one (docs/embedding.md,
//!   "Contexts"), and the host this is for calls across contexts at its entries only.
//!
//! What a context's state answers is the current context's (the builtins' iterators and
//! `hasInstance` the fast paths compare with, the prototypes `is_prototype` knows): for a value of
//! another context a fast path takes the general one. What must hold in every context does not
//! ask the state: an error is one in every context (`error::is_error_object`).
//!
//! **Freeing a context** (`Vm::free_context`) drops what the VM holds of it by count: its global
//! bindings, its global object, the values of its modules' top-level declarations. With them
//! goes everything of the program that is not held from elsewhere or by a cycle. What the VM
//! references without a count stays until the VM is dropped: the context's prototypes (objects
//! point at them through their shapes) and its modules' code (closures point into it). A freed
//! context is never made current again: a function of it called from JS runs in the caller's
//! context, its top-level names undefined and no global object (a bare name is not defined); the
//! host's call of it is refused by both APIs (a late call, `host::function_context` and
//! `Vm::context_live` tell it); its jobs are dropped. The prototypes and the code go at a
//! collection that finds nothing of the context left: no object whose shape leads to one of its
//! prototypes, no closure of its modules (`gc.rs`, "Contexts"). Its shapes stay (shapes are never
//! freed).

use crate::native::Realm;
use crate::object::Obj;
use crate::realm::{self, State};
use crate::rt::{self, Shape};
use crate::vm::Vm;

/// A context's part of the process state while another context is current.
pub(crate) struct Context {
    state: State,
    object_proto: *mut Obj,
    function_shape: *mut Shape,
    array_shape: *mut Shape,
    /// The host has not freed it.
    pub(crate) live: bool,
    /// The collector found nothing left of it and released its prototypes (`gc.rs`): it has no
    /// state any more, and cannot be made current.
    pub(crate) reclaimed: bool,
}

impl Context {
    /// The place of a context that is current: its state is the statics'.
    pub(crate) const fn parked() -> Context {
        Context { state: State::EMPTY, object_proto: core::ptr::null_mut(), function_shape: core::ptr::null_mut(), array_shape: core::ptr::null_mut(), live: true, reclaimed: false }
    }

    /// Exchanges this copy with the statics.
    unsafe fn exchange(&mut self) {
        unsafe {
            core::mem::swap(&mut *realm::state(), &mut self.state);
            let rt = rt::rt();
            core::mem::swap(&mut (*rt).object_proto, &mut self.object_proto);
            core::mem::swap(&mut (*rt).function_shape, &mut self.function_shape);
            core::mem::swap(&mut (*rt).array_shape, &mut self.array_shape);
        }
    }
}

impl Vm {
    /// The current context (the first is 0).
    pub fn current_context(&self) -> u32 {
        self.current
    }

    /// Whether the host has not freed `context` (a context of this VM).
    pub fn context_live(&self, context: u32) -> bool {
        self.contexts[context as usize].live
    }

    /// The global object of `context` (borrowed): undefined once the host has freed it.
    pub(crate) fn global_of(&self, context: u32) -> crate::value::Value {
        if context == self.current { realm::global_this() } else { self.contexts[context as usize].state.global_this() }
    }

    /// Makes `context` the current one.
    pub(crate) fn switch(&mut self, context: u32) {
        if context == self.current {
            return;
        }
        assert!((context as usize) < self.contexts.len(), "no such context");
        // A context is reclaimed once nothing of it is left: an entry that names it is a host's
        // that broke the API (a C context handle used past it).
        if self.contexts[context as usize].reclaimed {
            crate::vm::internal_error("a context used after it was freed and nothing of it was left");
        }
        unsafe {
            // The current one's state goes to its place, the other's comes from its own.
            self.contexts[self.current as usize].exchange();
            self.contexts[context as usize].exchange();
        }
        self.current = context;
    }

    /// A new context of the VM's realm: its own prototypes, global bindings and global object.
    /// The current context stays the current one.
    pub fn new_context(&mut self) -> u32 {
        crate::vm::check_broken();
        let realm: &'static Realm = realm::realm();
        let back = self.current;
        let id = self.contexts.len() as u32;
        unsafe { self.contexts[back as usize].exchange() };
        self.contexts.push(Context::parked());
        self.current = id;
        // The statics are empty: this is the first context's start over again.
        realm::init(realm);
        self.switch(back);
        id
    }

    /// Frees a context: see the module comment for what goes and what stays. Not the context whose
    /// code is running (the host frees a context after it has left it).
    pub fn free_context(&mut self, context: u32) {
        // A broken VM is left as it is (`vm.rs`, "Internal errors"): a host's handle of a context
        // may still be dropped.
        if crate::vm::is_broken() {
            return;
        }
        let w = context as usize;
        assert!(w < self.contexts.len(), "no such context");
        if !self.contexts[w].live {
            return;
        }
        assert!(!(self.running() && context == self.current), "a context freed while its code runs");
        self.contexts[w].live = false;
        self.release_context_slots(context);
        self.bridges.release(Some(context));
        if context == self.current {
            unsafe { (*realm::state()).release_globals() };
        } else {
            self.contexts[w].state.release_globals();
        }
    }

    /// Releases every context's realm objects: the VM is being dropped.
    pub(crate) fn release_contexts(&mut self) {
        for id in 0..self.contexts.len() as u32 {
            if !self.contexts[id as usize].reclaimed {
                self.switch(id);
                realm::release();
            }
        }
    }

    /// The freed contexts the collector may find dead, each with its state: not the current one
    /// (the statics are its state, and what the host does next is made with them).
    pub(crate) fn freed_contexts(&mut self) -> Vec<(u32, *mut State)> {
        let current = self.current;
        self.contexts
            .iter_mut()
            .enumerate()
            .filter(|(id, w)| !w.live && !w.reclaimed && *id as u32 != current)
            .map(|(id, w)| (id as u32, &raw mut w.state))
            .collect()
    }
}
