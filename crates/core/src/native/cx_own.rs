//! `Cx`: own properties (the enumerable keys, HasOwnProperty), defining a property without a
//! setter (CreateDataProperty), deleting one, computed keys, prototypes. The meanings are the
//! VM's (`own.rs`, `property.rs`, the interpreter's `delete`); these are the doors to them.

use super::{Class, Cx, Handle, Key, KeyRef, Name, Throw};
use crate::interp;
use crate::object::{Header, KIND_OBJECT, incref_if_heap, is_function_kind};
use crate::own;
use crate::property::{Def, define};
use crate::realm;
use crate::rt::{HIDDEN, intern};
use crate::string::convert;

/// A plain object or a function: what can hold own properties of any name.
fn holds_properties(o: &Handle) -> bool {
    let v = o.raw();
    v.is_object() && {
        let kind = unsafe { (*v.ptr::<Header>()).kind };
        kind == KIND_OBJECT || is_function_kind(kind)
    }
}

impl Cx {
    /// CreateNonEnumerableDataProperty(o, name, v) on a plain object or a function (an error's
    /// constructor makes its `message` with it), or under an internal name on an object of any
    /// kind (an array, a typed array, a proxy: a `WeakMap`'s entry on its key), where it is a
    /// named property of the object's own as a private field is (`interp/private.rs`). Nothing is
    /// checked: the object is one the builtin made, or the name an internal one (`Name::internal`,
    /// `new_internal_name`), which a closed object still takes. Panics for a primitive (the
    /// builtin's bug: it checks first).
    pub fn define_hidden(&mut self, o: &Handle, name: impl Key, v: &Handle) {
        assert!(o.is_object(), "define_hidden on a primitive");
        let atom = match name.key() {
            KeyRef::Text(t) => intern(t),
            KeyRef::Atom(atom) => atom,
        };
        // Of an array, a typed array or a proxy only an internal name: anything else would be a
        // property a program sees, which those kinds keep elsewhere (elements, a trap).
        debug_assert!(holds_properties(o) || crate::rt::is_internal_key(atom), "define_hidden of a program's name on an exotic object");
        unsafe { define(o.raw().ptr(), atom, v.raw(), Def::Data, HIDDEN) }
    }

    /// How V8 names an object in a message, without running JS: `#<A>` when its `constructor`,
    /// a data property of it or of a prototype, is a function named `A` (`#<Map>`, a class's
    /// instance), `#<Object>` otherwise. The VM's own messages name objects so ("Cannot set
    /// property size of #<Map> which has only a getter"). Of a function, its fixed text.
    pub fn object_tag(&mut self, o: &Handle) -> String {
        unsafe { crate::property::object_tag(o.raw()) }
    }

    /// A fresh name no program can spell, as `Name::internal` but made at run time: a builtin
    /// whose objects each need a key of their own keeps one per object (a `WeakMap` keeps its
    /// entries on their keys under it, `Cx::define_hidden`). No listing of keys shows it. It is
    /// never freed, as no symbol is: a program that makes such objects without end grows the
    /// symbol table, and past 2^31 - 1 symbols this is a RangeError.
    pub fn new_internal_name(&mut self) -> Result<Name, Throw> {
        match crate::rt::new_internal_symbol() {
            Some(key) => Ok(Name(key)),
            None => Err(self.symbols_full()),
        }
    }

    /// Removes `o`'s own property `name` (one a builtin made with `define_hidden`) without
    /// running anything: whether it had one. A primitive has no such property, nor has an array,
    /// a typed array or a proxy one under a program's name.
    pub fn delete_hidden(&mut self, o: &Handle, name: Name) -> bool {
        if !o.is_object() || (!holds_properties(o) && !crate::rt::is_internal_key(name.0)) {
            return false;
        }
        let obj = o.raw().ptr::<crate::object::Obj>();
        unsafe {
            if (*(*obj).shape).find(name.0).is_none() {
                return false;
            }
            crate::property::delete_own(obj, name.0);
        }
        true
    }

    /// CreateDataPropertyOrThrow(o, ToPropertyKey(key), v): an own, enumerable data property,
    /// defined without running a setter, also one inherited (`JSON.parse`, `Object.fromEntries`
    /// need this, not a Set); a TypeError over a property that is not configurable or on an
    /// object that is not extensible. On an array an index is its element (past the length, with
    /// holes between, as `set_index`); its `length` cannot be defined this way (a TypeError that
    /// says so, `error::unsupported`); another name is a property of the array's own (a match's
    /// `index`).
    pub fn create_data_property(&mut self, o: &Handle, key: &Handle, v: &Handle) -> Result<(), Throw> {
        if o.is_array() {
            if let Some(i) = convert::array_index(key.raw()) {
                return self.set_index(o, i as u64, v);
            }
        } else if !holds_properties(o) {
            return Err(self.type_error("Cannot define a property on a primitive"));
        }
        let js = self.js();
        let atom = convert::property_key(js, key.raw())?;
        if o.is_array() {
            // A key that converted to an index or to `length` is no name of the shape's.
            if atom == crate::rt::ATOM_LENGTH {
                return Err(self.unsupported("CreateDataProperty of an array's `length`"));
            }
            if let Some(i) = convert::index_of_units(crate::string::Units::Narrow(crate::rt::atom_wtf8(atom))) {
                let k = Handle::integer(i as i64);
                return self.create_data_property(o, &k, v);
            }
        }
        match unsafe { crate::property::define_checked(o.raw().ptr(), atom, v.raw(), Def::Data, 0) } {
            None => Ok(()),
            Some(why) => {
                let _ = crate::property::refused(js, why, atom);
                Err(Throw::pending())
            }
        }
    }

    /// DeletePropertyOrThrow(o, ToPropertyKey(key)), as `delete o[key]` in strict code: true, or a
    /// TypeError for what cannot be deleted (a string's units, a constructor's `prototype`).
    /// Deleting an array's element or `length` would make a hole (`unsupported`).
    pub fn delete(&mut self, o: &Handle, key: &Handle) -> Result<(), Throw> {
        let js = self.js();
        Self::result(unsafe { interp::delete_key(js, o.raw(), key.raw()) }).map(drop)
    }

    /// IsArray(v) (ECMA-262 7.2.2): an array, or a proxy whose target is one, to the end of a chain
    /// of proxies; a TypeError for a proxy that was revoked. What `Array.isArray`, JSON, `concat`,
    /// `flat`, the species of a new array and `Object.prototype.toString` ask. `Handle::is_array`
    /// is the other question: whether the value itself is an array, whose elements are read where
    /// they are.
    pub fn is_array(&mut self, v: &Handle) -> Result<bool, Throw> {
        if v.is_array() {
            return Ok(true);
        }
        match v.proxy_target() {
            Some((_, true)) => Err(self.type_error("Cannot perform 'IsArray' on a proxy that has been revoked")),
            Some((target, false)) => Ok(target.is_array()),
            None => Ok(false),
        }
    }

    /// HasOwnProperty(o, ToPropertyKey(key)) on the value as it is (ToObject is the builtin's
    /// step): an array's or a string's indices and `length`, an object's or a function's
    /// properties, a function's `length` and `name`, a constructor's `prototype`.
    pub fn has_own(&mut self, o: &Handle, key: &Handle) -> Result<bool, Throw> {
        let js = self.js();
        Ok(unsafe { own::has_own(js, o.raw(), key.raw()) }?)
    }

    /// The object a property lookup on `o` continues with after its own properties (its
    /// prototype; String / Number / Boolean.prototype for a primitive). `None` for an object whose
    /// prototype is null, and for undefined and null.
    pub fn prototype_of(&mut self, o: &Handle) -> Option<Handle> {
        unsafe { own::prototype_of(o.raw()) }.map(Handle::from_raw)
    }

    /// The prototype the VM made for `class` (what `C.prototype` reads). Panics when the realm
    /// did not register `class` (a builtin's bug).
    pub fn class_prototype(&mut self, class: &'static Class) -> Handle {
        let p = realm::class_prototype(class).unwrap_or_else(|| panic!("class {} is not in the realm", class.name));
        unsafe { incref_if_heap(p) };
        Handle::from_raw(p)
    }

    /// The constructor the VM made for `class` (what its global binding held at the start: an
    /// accessor that returns it, `Iterator.prototype.constructor`). Panics when the realm did not
    /// register `class`, or before its globals are made (no JS has run yet).
    pub fn class_constructor(&mut self, class: &'static Class) -> Handle {
        let f = realm::class_constructor(class).unwrap_or_else(|| panic!("class {} has no constructor yet", class.name));
        unsafe { incref_if_heap(f) };
        Handle::from_raw(f)
    }

    /// The names of `o`'s own enumerable properties as strings, in JS's order (integer indices
    /// ascending, then the others in the order they were added): EnumerableOwnProperties(o, key)
    /// on the value as it is (ToObject is the builtin's step, before this). A number or a
    /// boolean has none, a string its indices.
    pub fn own_keys(&mut self, o: &Handle) -> Vec<Handle> {
        unsafe { own::own_keys(o.raw()) }.into_iter().map(Handle::from_raw).collect()
    }

    /// The symbols among `o`'s own property keys, in the order they were added (in JS's order of
    /// own keys they follow every string key): the enumerable ones only when `enumerable`
    /// (`Object.assign`), all of them otherwise (`Object.getOwnPropertySymbols`). On the value
    /// as it is: a primitive has none.
    pub fn own_symbols(&mut self, o: &Handle, enumerable: bool) -> Vec<Handle> {
        unsafe { own::own_symbols(o.raw(), enumerable) }.into_iter().map(Handle::from_raw).collect()
    }

    /// `o[key]` when `o` still has `key` (a string or a symbol, as `own_keys` and `own_symbols`
    /// give them) as an own enumerable property, `None` otherwise: the step of
    /// EnumerableOwnProperties (`Object.values`) and of `Object.assign` after the keys are
    /// listed, where a getter run for an earlier key may have deleted a later one or made it
    /// non-enumerable. On a plain object or a function the slot's flags are read where they
    /// are; anything else is asked for its descriptor.
    pub fn get_own_enumerable(&mut self, o: &Handle, key: &Handle) -> Result<Option<Handle>, Throw> {
        if holds_properties(o) && (key.is_string() || key.is_symbol()) {
            let js = self.js();
            let Some(atom) = convert::existing_key(js, key.raw())? else { return Ok(None) };
            let obj = o.raw().ptr::<crate::object::Obj>();
            let shape = unsafe { (*obj).shape };
            let Some(slot) = (unsafe { (*shape).find(atom) }) else { return Ok(None) };
            if unsafe { (*shape).flag(slot) } & HIDDEN != 0 {
                return Ok(None);
            }
            if unsafe { (*shape).is_accessor(slot) } {
                return self.get_key(o, key).map(Some);
            }
            // A data property: its value, read where it is (no JS runs).
            let v = unsafe { *crate::property::slot_ptr(obj, slot) };
            unsafe { incref_if_heap(v) };
            return Ok(Some(Handle::from_raw(v)));
        }
        match self.own_property(o, key)? {
            Some(d) if d.enumerable == Some(true) => self.get_key(o, key).map(Some),
            _ => Ok(None),
        }
    }

    /// `o[key]` for a key that is a value (ToPropertyKey of it), as computed member access in the
    /// source reads it: an index into an array or a string, a named property otherwise.
    pub fn get_key(&mut self, o: &Handle, key: &Handle) -> Result<Handle, Throw> {
        let js = self.js();
        Self::result(unsafe { interp::get_elem_slow(js, o.raw(), key.raw()) })
    }

    /// `o[key] = v` for a key that is a value, as computed member assignment in the source.
    pub fn set_key(&mut self, o: &Handle, key: &Handle, v: &Handle) -> Result<(), Throw> {
        let js = self.js();
        Self::result(unsafe { interp::set_elem_slow(js, o.raw(), key.raw(), v.raw()) }).map(drop)
    }

    /// CreateDataProperty(o, name, v) under a name that is no index and not `length`: an own,
    /// enumerable data property of a plain object, a function or an array, defined without
    /// running a setter (a match result's `index`, its `groups`' names), on an object the builtin
    /// made. Panics for anything else (the builtin's bug).
    pub fn define_data(&mut self, o: &Handle, name: impl Key, v: &Handle) {
        assert!(holds_properties(o) || o.is_array(), "define_data on something other than an object, a function or an array");
        let atom = match name.key() {
            KeyRef::Text(t) => intern(t),
            KeyRef::Atom(atom) => atom,
        };
        assert!(
            !(o.is_array()
                && (atom == crate::rt::ATOM_LENGTH
                    || convert::index_of_units(crate::string::Units::Narrow(crate::rt::atom_wtf8(atom))).is_some())),
            "define_data of an array's index or `length`"
        );
        unsafe { define(o.raw().ptr(), atom, v.raw(), Def::Data, 0) }
    }
}
