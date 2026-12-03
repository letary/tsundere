//! Worlds: several programs in one VM, each with its own global object and its own builtins.
//!
//! A host that swaps projects (a launcher that starts an app, a reload) gives each one a fresh
//! world: what one program does to `Array.prototype` or to the global object, the next does not
//! see. A world is the realm's objects made once more (`realm::init`): the prototypes, the
//! global bindings, the shapes that hang off them. The heap, the atoms, the symbols and the
//! register stack are the VM's, shared: a value of one world can be handed to another.
//!
//! **One world is current.** The realm's state is a static (`realm::STATE`) the interpreter
//! and the builtins read with no indirection, with three pointers of the runtime beside it
//! (`Runtime::object_proto`, `function_shape`, `array_shape`). Making another world current
//! exchanges those with the copy the VM keeps (`Vm::switch`): some forty words, paid when the
//! host names another world than the last one, never by JS. So:
//!
//! - what the host asks for in a world (an object, a function, source evaluated) is made with
//!   that world's prototypes: `Vm::enter_in`, which every door of the C API goes through;
//! - JS that calls a function of another world does **not** change the current world: the
//!   function's own literals are its world's (their shapes were fixed when its module was
//!   loaded), what the builtins make while it runs is the caller's. A known difference from
//!   JS, where a function carries its realm; the host this is for does not call across worlds
//!   but for a late callback of a world it is tearing down.
//!
//! **Freeing a world** (`Vm::free_world`) drops what the VM holds of it by count: its global
//! bindings, its global object, the values of its modules' top-level declarations. With them
//! goes everything of the program that is not held from elsewhere or by a cycle. What the VM
//! references without a count stays until the VM is dropped: the world's prototypes (objects
//! point at them through their shapes) and its modules' code (closures point into it). A
//! closure of a freed world that is still called reads its top-level names as undefined. The
//! prototypes and the code go at a collection that finds nothing of the world left: no object
//! whose shape leads to one of its prototypes, no closure of its modules (`gc.rs`, "Worlds").
//! Its shapes stay (shapes are never freed).

use crate::native::Realm;
use crate::object::Obj;
use crate::realm::{self, State};
use crate::rt::{self, Shape};
use crate::vm::Vm;

/// A world's part of the process state while another world is current.
pub(crate) struct World {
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

impl World {
    /// The place of a world that is current: its state is the statics'.
    pub(crate) const fn parked() -> World {
        World { state: State::EMPTY, object_proto: core::ptr::null_mut(), function_shape: core::ptr::null_mut(), array_shape: core::ptr::null_mut(), live: true, reclaimed: false }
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
    /// The current world (the first is 0).
    pub fn current_world(&self) -> u32 {
        self.current
    }

    /// Makes `world` the current one.
    pub(crate) fn switch(&mut self, world: u32) {
        if world == self.current {
            return;
        }
        assert!((world as usize) < self.worlds.len(), "no such world");
        if self.worlds[world as usize].reclaimed {
            crate::vm::fatal("a world used after it was freed and nothing of it was left");
        }
        unsafe {
            // The current one's state goes to its place, the other's comes from its own.
            self.worlds[self.current as usize].exchange();
            self.worlds[world as usize].exchange();
        }
        self.current = world;
    }

    /// A new world of the VM's realm: its own prototypes, global bindings and global object.
    /// The current world stays the current one.
    pub fn new_world(&mut self) -> u32 {
        let realm: &'static Realm = realm::realm();
        let back = self.current;
        let id = self.worlds.len() as u32;
        unsafe { self.worlds[back as usize].exchange() };
        self.worlds.push(World::parked());
        self.current = id;
        // The statics are empty: this is the first world's start over again.
        realm::init(realm);
        self.switch(back);
        id
    }

    /// Frees a world: see the module comment for what goes and what stays. Not the world whose
    /// code is running (the host frees a world after it has left it).
    pub fn free_world(&mut self, world: u32) {
        let w = world as usize;
        assert!(w < self.worlds.len(), "no such world");
        if !self.worlds[w].live {
            return;
        }
        assert!(!(self.running() && world == self.current), "a world freed while its code runs");
        self.worlds[w].live = false;
        self.release_world_slots(world);
        if world == self.current {
            unsafe { (*realm::state()).release_globals() };
        } else {
            self.worlds[w].state.release_globals();
        }
    }

    /// Releases every world's realm objects: the VM is being dropped.
    pub(crate) fn release_worlds(&mut self) {
        for id in 0..self.worlds.len() as u32 {
            if !self.worlds[id as usize].reclaimed {
                self.switch(id);
                realm::release();
            }
        }
    }

    /// The freed worlds the collector may find dead, each with its state: not the current one
    /// (the statics are its state, and what the host does next is made with them).
    pub(crate) fn freed_worlds(&mut self) -> Vec<(u32, *mut State)> {
        let current = self.current;
        self.worlds
            .iter_mut()
            .enumerate()
            .filter(|(id, w)| !w.live && !w.reclaimed && *id as u32 != current)
            .map(|(id, w)| (id as u32, &raw mut w.state))
            .collect()
    }
}
