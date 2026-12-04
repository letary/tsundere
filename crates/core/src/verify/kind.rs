//! What the verifier knows a register holds (`Kind`), and how two paths' knowledge meets at a
//! join (`Kind::join`): the abstract values of the dataflow in `flow.rs`.
//!
//! The order is "knows less": a join gives the most a register is known to hold on both paths,
//! and `Uninit`, which nothing may read, is the top. A kind is a fact about the bits in the
//! register (`F64`: a double; `I32`: an int32-tagged value; `Val`: some value a program may see)
//! or about what they point to and how they pair with the next register (an iterator's two
//! registers, a `for..in`'s keys and position, a cell and what it holds).

use crate::vm::Ty;

/// What a cell holds, for every cell a register of that kind can hold: a value of this kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Content {
    Val,
    F64,
    I32,
}

impl Content {
    /// Every value of `self` is one of `other`.
    pub(super) fn within(self, other: Content) -> bool {
        self == other || other == Content::Val
    }

    pub(super) fn kind(self) -> Kind {
        match self {
            Content::Val => Kind::Val,
            Content::F64 => Kind::F64,
            Content::I32 => Kind::I32,
        }
    }

    pub(super) fn of_ty(t: Ty) -> Content {
        match t {
            Ty::Dyn => Content::Val,
            Ty::F64 => Content::F64,
            Ty::I32 => Content::I32,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// Nothing may read it: not written on some path, a call window's link (a raw pointer), a
    /// slot a call or a `yield` left behind, a pair taken apart.
    Uninit,
    /// A value a program may see: a number, a primitive, a string, a symbol, a BigInt, an object.
    /// Never a cell, a raw pointer or one of the VM's own patterns (`EXCEPTION`, `GENERATOR`, a
    /// hole).
    Val,
    /// A double: what the `..F` opcodes read as an `f64`.
    F64,
    /// An int32-tagged value: what the `..W` opcodes read as an `i32`.
    I32,
    /// An array object (`NewArr`, `NewArrK`, `IterRest`): what `ArrPush`, `ArrSpread` and a spread call's
    /// argument list read as an `Array` without a test.
    Arr,
    /// An object `NewObj` made: what `CopyProps` defines on without a test.
    Obj,
    /// The first register of a sync iterator (`IterInit`): an array or a string the VM walks
    /// with the position in the next register, an iterator object, a generator, or undefined
    /// once finished. Readable as a value; only `IterInit` makes it, so it always pairs with
    /// the `IterState` it was made with.
    IterHead,
    /// The second register of a sync iterator: an int32 position, the `next` method, or the
    /// VM's `GENERATOR` pattern. Never read as a value.
    IterState,
    /// The keys of a `for..in` (`ForIn`): an array of strings with no holes, which no program
    /// sees. Never read as a value.
    ForInKeys,
    /// The position of a `for..in`: an int32.
    ForInPos,
    /// A cell: what it holds always has this kind (`NewCell`'s B says it, and the cell starts
    /// as a value of it), and every write keeps it so.
    Cell(Content),
    /// A closure of the class constructor `Closure` just made (the function's index), which
    /// `Class` turns into a class: nothing else has seen it.
    NewClass(u16),
    /// A typed function of the module (its index), or undefined: called only directly, with
    /// exactly its parameters, and never a value (it trusts its arguments).
    TypedFn(u16),
}

impl Kind {
    /// The register holds a value a program may see (a generic opcode may read it).
    pub(super) fn is_value(self) -> bool {
        matches!(self, Kind::Val | Kind::F64 | Kind::I32 | Kind::Arr | Kind::Obj | Kind::IterHead | Kind::ForInPos)
    }

    /// The register holds a number (no BigInt): a bitwise operator with it gives an int32.
    pub(super) fn is_number(self) -> bool {
        matches!(self, Kind::F64 | Kind::I32 | Kind::ForInPos)
    }

    /// What a cell that the value is stored in holds (`is_value` kinds only).
    pub(super) fn content(self) -> Content {
        match self {
            Kind::F64 => Content::F64,
            Kind::I32 | Kind::ForInPos => Content::I32,
            _ => Content::Val,
        }
    }

    /// The kind a copy of the register has (`Move`): `None` for what may not be copied.
    pub(super) fn copied(self) -> Option<Kind> {
        Some(match self {
            Kind::Val | Kind::F64 | Kind::I32 | Kind::Arr | Kind::Obj => self,
            // A copy of the iterated value is only a value: it pairs with no state.
            Kind::IterHead => Kind::Val,
            Kind::ForInPos => Kind::I32,
            Kind::Cell(c) => Kind::Cell(c),
            Kind::TypedFn(p) => Kind::TypedFn(p),
            Kind::Uninit | Kind::IterState | Kind::ForInKeys | Kind::NewClass(_) => return None,
        })
    }

    /// What the register holds on either of two paths.
    pub(super) fn join(self, other: Kind) -> Kind {
        use Kind::*;
        if self == other {
            return self;
        }
        match (self, other) {
            (Uninit, _) | (_, Uninit) => Uninit,
            _ if self.is_value() && other.is_value() => {
                if self.content() == other.content() && self.content() != Content::Val {
                    self.content().kind()
                } else {
                    Val
                }
            }
            _ => Uninit,
        }
    }

    pub(super) fn name(self) -> String {
        match self {
            Kind::Uninit => "nothing (not written on every path)".into(),
            Kind::Val => "a value".into(),
            Kind::F64 => "an f64".into(),
            Kind::I32 => "an i32".into(),
            Kind::Arr => "a new array".into(),
            Kind::Obj => "a new object".into(),
            Kind::IterHead => "an iterator's value".into(),
            Kind::IterState => "an iterator's state".into(),
            Kind::ForInKeys => "a for..in's keys".into(),
            Kind::ForInPos => "a for..in's position".into(),
            Kind::Cell(c) => format!("a cell of {}", c.kind().name()),
            Kind::NewClass(p) => format!("the new class constructor fn#{p}"),
            Kind::TypedFn(p) => format!("the typed function fn#{p}"),
        }
    }
}

/// Where a function's frame is with respect to its generator (`GenStart` / `AsyncStart`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    /// A frame a call entered: no generator owns it (yet).
    Called,
    /// A frame a generator's `resume` built: `Yield`, `Resume` and `ResumeRaw` find their
    /// generator through it.
    Resumed,
    /// One or the other, depending on the path.
    Either,
}

impl Mode {
    fn join(self, other: Mode) -> Mode {
        if self == other { self } else { Mode::Either }
    }
}

/// What the verifier knows at an instruction: each register's kind and the frame's mode.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct State {
    pub(super) regs: Vec<Kind>,
    pub(super) mode: Mode,
}

impl State {
    /// Joins `other` into `self`; whether `self` changed.
    pub(super) fn join_from(&mut self, other: &State) -> bool {
        let mut changed = false;
        for (a, b) in self.regs.iter_mut().zip(&other.regs) {
            let j = a.join(*b);
            if j != *a {
                *a = j;
                changed = true;
            }
        }
        let m = self.mode.join(other.mode);
        if m != self.mode {
            self.mode = m;
            changed = true;
        }
        changed
    }
}
