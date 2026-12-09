//! What the compiler (`tsundere-compiler`) asks of the runtime while it builds a module: the atoms of the
//! names it sees, its string constants, the shapes of its object literals. The runtime's state is
//! process-wide and not thread-safe (rt.rs), so each function takes the runtime lock for its call:
//! modules compiled on several threads at once take turns, and none can run while a VM on another
//! thread holds the lock.

use crate::rt::{self, Shape};
use crate::string::{self, convert};
use crate::value::Value;

pub use crate::string::Units;
pub use crate::string::convert::index_of_units;

/// The atom of a property name.
pub fn intern(name: &str) -> u32 {
    let _rt = rt::lock();
    rt::intern(name)
}

/// The text of an atom (a lone surrogate as U+FFFD): a function's `name` from its property key.
pub fn atom_text(atom: u32) -> String {
    let _rt = rt::lock();
    rt::atom_name(atom)
}

/// The atom of a name given as UTF-16 code units (a string literal's, lone surrogates kept): the
/// same atom a string with these units gets at run time.
pub fn intern_units(u: &[u16]) -> u32 {
    let _rt = rt::lock();
    string::intern_units(u)
}

/// The atom of a number as a property key (`{1: x}`, `o[1]`): the atom of its ToString.
pub fn number_key(f: f64) -> u32 {
    let _rt = rt::lock();
    convert::number_key(f)
}

/// A string constant with these code units (owned: one count, which the `Proto` it goes into
/// takes over, `Proto::new`).
pub fn string(u: &[u16]) -> Value {
    let _rt = rt::lock();
    string::from_units(u)
}

/// A BigInt constant whose decimal text this is (owned, as a string constant), `None` past the
/// engine's size limit (`bigint::MAX_BITS`).
pub fn bigint(text: &str) -> Option<Value> {
    let _rt = rt::lock();
    crate::bigint::parse(string::Units::Narrow(text.as_bytes()))
}

/// The shape of an object literal with these keys, all stored inline, with room for `cap`
/// properties inline (the size `NewObj` allocates; `cap` >= the number of keys: a literal that
/// defines more properties after its first ones keeps them inline too).
pub fn literal_shape(keys: &[u32], cap: u32) -> *mut Shape {
    let fields: Vec<(u32, crate::vm::Ty)> = keys.iter().map(|k| (*k, crate::vm::Ty::Dyn)).collect();
    typed_literal_shape(&fields, cap)
}

/// `literal_shape` of a literal whose keys have kinds (docs/objects.md, "Literal layouts"): a key
/// of `F64` / `I32` is a slot that holds a number of that kind from the object's creation, so the
/// values `NewObj` takes for it are numbers of that kind (the verifier proves it). With a number's
/// key, at most `structs::MAX_FIELDS` keys.
pub fn typed_literal_shape(fields: &[(u32, crate::vm::Ty)], cap: u32) -> *mut Shape {
    assert!(fields.len() <= cap as usize, "a literal's shape with more keys than inline slots");
    assert!(
        fields.len() <= crate::structs::MAX_FIELDS || fields.iter().all(|f| f.1 == crate::vm::Ty::Dyn),
        "a typed literal of more than {} keys",
        crate::structs::MAX_FIELDS
    );
    let _rt = rt::lock();
    rt::literal_shape(fields, cap)
}
