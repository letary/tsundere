//! Dictionary shapes.
//!
//! An object used as a table would walk the tree one new shape per key, each with a copy of the
//! key list. Past `DICT_LIMIT` properties an object gets a shape of its own instead (`dict`): not
//! in the tree, changed in place when the object gains, loses or redefines a property, and freed
//! with the object. It has what the tree shape it came from had (prototype, inline capacity, the
//! slots in the same places), so everything that reads a shape reads it the same way. A deleted
//! property leaves its slot behind as a hole (`TOMBSTONE` in `keys`, undefined in the slot), so a
//! delete does not move the others; the holes are squeezed out when they are half of the slots
//! (`property::delete_own`).
//!
//! **No cache is ever proved by a dictionary shape**: it changes under its address, and that
//! address can be another object's shape after it is freed, while a tree shape is never freed
//! and never changes. The places that would record one refuse it: a site's cache and the cached
//! add (`interp::props::Site`), the shared cache (`interp::poly::fill`), the shape `new`
//! remembers for a constructor (`func::new_this`). A dictionary object that is a prototype moves
//! the epoch on every change, as any prototype does on a change of shape.

use super::{Integrity, Shape, TOMBSTONE, Transitions, root_in};
use crate::object::Obj;

impl Shape {
    /// A dictionary shape with the layout of `this` (a tree shape): the shape of one object from
    /// now on. The caller gives it to that object and frees it with it (`free_dict`).
    ///
    /// # Safety
    ///
    /// `this` is a live shape.
    pub(crate) unsafe fn to_dict(this: *const Shape) -> *mut Shape {
        unsafe {
            let t = &*this;
            debug_assert!(!t.dict);
            Box::into_raw(Box::new(Shape {
                proto: t.proto,
                inline_cap: t.inline_cap,
                keys: t.keys.clone(),
                flags: t.flags.clone(),
                has_accessor: t.has_accessor,
                has_readonly: t.has_readonly,
                counted: t.counted,
                is_proto: t.is_proto,
                extensible: t.extensible,
                kind: t.kind,
                root: t.root,
                parent: core::ptr::null_mut(),
                transitions: Transitions::default(),
                table: Some(t.keys.iter().enumerate().map(|(i, k)| (*k, i as u32)).collect()),
                dict: true,
                holes: 0,
                stamp: super::next_stamp(),
                kinds: None,
                typed: false,
                free_list: core::ptr::null_mut(),
            }))
        }
    }

    /// Frees a dictionary shape whose object is gone.
    ///
    /// # Safety
    ///
    /// `this` came from `to_dict` and no object has it any more.
    pub(crate) unsafe fn free_dict(this: *mut Shape) {
        unsafe {
            debug_assert!((*this).dict);
            drop(Box::from_raw(this));
        }
    }

    /// A dictionary shape gains `atom` with `flags` in the next slot.
    pub(crate) fn dict_add(&mut self, atom: u32, flags: u8) {
        debug_assert!(self.dict);
        self.stamp = super::next_stamp();
        let slot = self.keys.len();
        self.keys.push(atom);
        if flags != 0 || !self.flags.is_empty() {
            self.flags.resize(slot, 0);
            self.flags.push(flags);
            self.reflags();
        }
        self.table.as_mut().unwrap().insert(atom, slot as u32);
    }

    /// The flags of `slot` of a dictionary shape change.
    pub(crate) fn dict_reflag(&mut self, slot: usize, flags: u8) {
        debug_assert!(self.dict);
        self.stamp = super::next_stamp();
        self.flags.resize(self.keys.len(), 0);
        self.flags[slot] = flags;
        self.reflags();
    }

    /// A dictionary shape whose objects' prototype becomes `proto` (null: none), counted or not,
    /// in place (`Object.setPrototypeOf`). `proto` becomes a prototype, if it was not one.
    pub(crate) fn dict_rebase(&mut self, proto: *mut Obj, counted: bool) {
        debug_assert!(self.dict);
        self.stamp = super::next_stamp();
        self.root = root_in(proto, self.inline_cap, self.kind, counted, self.is_proto);
        self.proto = proto;
        self.counted = counted;
    }

    /// A dictionary shape closed to `level`, in place.
    pub(crate) fn dict_restrict(&mut self, level: Integrity) {
        debug_assert!(self.dict);
        self.stamp = super::next_stamp();
        let flags: Vec<u8> = (0..self.keys.len()).map(|i| level.flags(self.keys[i], self.flag(i))).collect();
        self.flags = if flags.iter().all(|f| *f == 0) { Vec::new() } else { flags };
        self.extensible = false;
        self.reflags();
    }

    /// The property in `slot` of a dictionary shape goes: the slot stays, as a hole.
    pub(crate) fn dict_delete(&mut self, slot: usize) {
        debug_assert!(self.dict);
        self.stamp = super::next_stamp();
        self.table.as_mut().unwrap().remove(&self.keys[slot]);
        self.keys[slot] = TOMBSTONE;
        self.holes += 1;
        if slot < self.flags.len() && self.flags[slot] != 0 {
            self.flags[slot] = 0;
            self.reflags();
        }
    }

    /// A dictionary shape without its holes: the live slots, in their order, become slots
    /// `0..`. Returns, for each new slot, the slot it was (the caller moves the values).
    pub(crate) fn dict_squeeze(&mut self) -> Vec<usize> {
        debug_assert!(self.dict);
        self.stamp = super::next_stamp();
        let old: Vec<usize> = (0..self.keys.len()).filter(|i| self.keys[*i] != TOMBSTONE).collect();
        let had_flags = !self.flags.is_empty();
        let flags: Vec<u8> = old.iter().map(|i| self.flag(*i)).collect();
        self.keys = old.iter().map(|i| self.keys[*i]).collect();
        self.flags = if had_flags { flags } else { Vec::new() };
        self.table = Some(self.keys.iter().enumerate().map(|(i, k)| (*k, i as u32)).collect());
        self.holes = 0;
        old
    }
}
