//! `Cx`: what `JSON.parse` builds its values with, each at once where it is complete. A member's
//! name is interned from the units of the text, with no string made for it (`name_of_units`); an
//! object is made at its `}` from all its members, with its final shape and its slots allocated
//! once (`object_from_members`), the shape of the last one reused while the names repeat
//! (`ShapeHint`); an array at its `]` from the tail of the parser's stack of values
//! (`array_from_tail`).

use super::{Cx, Handle, Name};
use crate::object::{Header, KIND_OBJECT, OBJECT_HEAD, Obj, Object, inline_slots, new_array};
use crate::property::{Def, define};
use crate::rt::{self, Shape, object_shape};
use crate::string::{Units, units_to_wtf8};
use crate::value::Value;

/// The most members an object made at once keeps, all in inline slots: an object literal's most,
/// whose cell is still of the heap's size classes. An object of more is made member by member.
const MOST_INLINE: usize = 60;

/// The shape `object_from_members` gave the last object it made with this hint: the next object
/// of the same names in the same order gets it with no lookup (the elements of an array of
/// records). Opaque; the default names no shape. A hint kept past the shapes' being freed
/// (`shape::SHAPES_FREED`) names none either.
#[derive(Clone, Copy)]
pub struct ShapeHint {
    shape: *mut Shape,
    freed: u64,
}

impl Default for ShapeHint {
    fn default() -> ShapeHint {
        ShapeHint { shape: core::ptr::null_mut(), freed: 0 }
    }
}

impl Cx {
    /// The name whose text is these units: the atom a string of them has as a property key
    /// (`string::atom_of`), with no string made.
    pub fn name_of_units(&mut self, u: Units) -> Name {
        Name(match u {
            Units::Narrow(b) if b.is_ascii() => rt::intern_wtf8(b),
            Units::Wide(w) if w.len() <= 32 && w.iter().all(|c| *c < 0x80) => {
                let mut b = [0u8; 32];
                for (d, c) in b.iter_mut().zip(w) {
                    *d = *c as u8;
                }
                rt::intern_wtf8(&b[..w.len()])
            }
            u => rt::intern_wtf8(&units_to_wtf8(u)),
        })
    }

    /// An array of the values `items[from..]`, which move into it (`items` is left `from` long):
    /// a parser that keeps the elements of every open array on one stack makes each array with
    /// no vector of its own.
    pub fn array_from_tail(&mut self, items: &mut Vec<Handle>, from: usize) -> Handle {
        let n = items.len() - from;
        unsafe {
            // The handles are values (`repr(transparent)`), each owning its count, which the array
            // takes over: the vector forgets them first.
            items.set_len(from);
            let a = new_array(items.as_ptr().add(from) as *const Value, n);
            Handle::from_raw(Value::object(a as *const Header))
        }
    }

    /// A plain object of `Object.prototype` with the members `members[from..]` (which move into
    /// it; `members` is left `from` long) as its own enumerable data properties in their order,
    /// each defined as CreateDataProperty defines it (no setter runs, `__proto__` is a name like
    /// any): a repeated name keeps its first place and takes its last value. The object is the
    /// one an object literal of the same names gives (its shape grown from the root whose inline
    /// capacity is the number of names, every value inline): the shape `hint` names when its
    /// names are these, which costs a comparison of the names and no lookup, else the one they
    /// lead to, which `hint` names from then on. Of no members, or more than an object literal
    /// keeps inline, the object is `Cx::object`'s with the members defined one by one.
    pub fn object_from_members(&mut self, members: &mut Vec<(Name, Handle)>, from: usize, hint: &mut ShapeHint) -> Handle {
        let n = members.len() - from;
        unsafe {
            let proto = (*rt::rt()).object_proto;
            let freed = crate::shape::SHAPES_FREED;
            let m = &members[from..];
            let s = hint.shape;
            let predicted = !s.is_null()
                && hint.freed == freed
                && (*s).proto == proto
                && (*s).keys.len() == n
                && (*s).keys.iter().zip(m).all(|(k, (name, _))| *k == name.0);
            let shape = if predicted {
                s
            } else if n == 0 || n > MOST_INLINE {
                return self.object_by_members(members, from);
            } else {
                let mut keys: Vec<u32> = Vec::with_capacity(n);
                for (name, _) in m {
                    if !keys.contains(&name.0) {
                        keys.push(name.0);
                    }
                }
                let s = object_shape(proto, &keys);
                *hint = ShapeHint { shape: s, freed };
                s
            };
            let cap = (*shape).inline_cap as usize;
            let o = rt::alloc_cell(OBJECT_HEAD + 8 * cap) as *mut Object;
            o.write(Object { obj: Obj { hdr: Header { rc: 1, kind: KIND_OBJECT, a: 0, b: 0, c: 0 }, shape }, extra: core::ptr::null_mut() });
            let slots = inline_slots(o);
            // The vector forgets the members first: their counts move into the slots.
            let src = members.as_ptr().add(from);
            members.set_len(from);
            if cap == n {
                for i in 0..n {
                    *slots.add(i) = src.add(i).read().1.into_raw();
                }
            } else {
                // A name repeated: each value goes to its name's slot, the later one replacing.
                for i in 0..cap {
                    *slots.add(i) = Value::UNDEFINED;
                }
                for i in 0..n {
                    let (name, v) = src.add(i).read();
                    let slot = (*shape).find(name.0).expect("the shape has every name");
                    crate::interp::set(slots.add(slot), v.into_raw());
                }
            }
            Handle::from_raw(Value::object(o as *const Header))
        }
    }

    /// `object_from_members` as CreateDataProperty of each member in turn on a new object.
    #[cold]
    fn object_by_members(&mut self, members: &mut Vec<(Name, Handle)>, from: usize) -> Handle {
        let o = self.object();
        for (name, v) in members.drain(from..) {
            // A new plain object is extensible and has no property that is not configurable:
            // nothing is refused.
            unsafe { define(o.raw().ptr::<Obj>(), name.0, v.raw(), Def::Data, 0) };
        }
        o
    }
}
