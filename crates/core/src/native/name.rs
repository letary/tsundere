//! Property names as a builtin gives them: as text, or interned once (`Name`), so that a builtin
//! that reads the same property in a loop does not hash its text on every call.

use crate::rt;

/// A property name interned once (an atom). The names the VM itself knows are constants
/// (`Name::LENGTH`, ...); `Cx::name` interns any other. A name is never freed, so keeping one is
/// fine (unlike a `Handle`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(transparent)]
pub struct Name(pub(crate) u32);

impl Name {
    /// The name's number: what an embedder hands across a boundary (the C API's `tsun_atom`) and
    /// gives back to `of_atom`.
    pub fn atom(self) -> u32 {
        self.0
    }

    /// The name of a number `atom` gave, `None` for a number that names none (no string was
    /// interned as it, or a symbol's). Names are never freed, so a number stays good.
    pub fn of_atom(atom: u32) -> Option<Name> {
        (!rt::is_symbol_key(atom) && atom < rt::atom_count()).then_some(Name(atom))
    }

    pub const LENGTH: Name = Name(rt::ATOM_LENGTH);
    pub const PROTOTYPE: Name = Name(rt::ATOM_PROTOTYPE);
    pub const NAME: Name = Name(rt::ATOM_NAME);
    pub const MESSAGE: Name = Name(rt::ATOM_MESSAGE);
    pub const TO_STRING: Name = Name(rt::ATOM_TO_STRING);
    pub const VALUE_OF: Name = Name(rt::ATOM_VALUE_OF);
    pub const CONSTRUCTOR: Name = Name(rt::ATOM_CONSTRUCTOR);
    pub const NEXT: Name = Name(rt::ATOM_NEXT);
    pub const DONE: Name = Name(rt::ATOM_DONE);
    pub const VALUE: Name = Name(rt::ATOM_VALUE);
    pub const RETURN: Name = Name(rt::ATOM_RETURN);
    pub const THROW: Name = Name(rt::ATOM_THROW);

    /// A name no program can spell: one of `rt::INTERNAL_KEYS` symbols that no value of the
    /// program's is and no listing of keys shows. A builtin keeps the state of the objects it
    /// makes under these, as hidden properties (`Cx::define_hidden`, `Cx::own_data`): an
    /// iterator's position. The builtin gives each a meaning; they are not otherwise reserved.
    pub const fn internal(i: u32) -> Name {
        assert!(i < rt::INTERNAL_KEYS, "no such internal name");
        Name(rt::SYM_INTERNAL + i)
    }
}

/// What `Cx::get` and `Cx::set` take as a property name: text (`"lastIndex"`) or a `Name`. Text is
/// looked up for a read and interned for a write; a name that is an array index (`"0"`) is an
/// element either way.
pub trait Key: sealed::Sealed {
    #[doc(hidden)]
    fn key(&self) -> KeyRef<'_>;
}

/// The two forms of a key (`Key::key`); not for builtins to match on.
#[doc(hidden)]
pub enum KeyRef<'a> {
    Text(&'a str),
    Atom(u32),
}

impl Key for &str {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Text(self)
    }
}

impl Key for Name {
    fn key(&self) -> KeyRef<'_> {
        KeyRef::Atom(self.0)
    }
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for &str {}
    impl Sealed for super::Name {}
}
