//! `Cx`: what the sorts of numbers ask of the VM to order them without a call or a string per
//! comparison: whether a comparator is the difference of its two parameters (`(a, b) => a - b`),
//! which `Array.prototype.sort` and the typed arrays' then compute themselves, and the text ToString
//! gives a number, which the default order compares.

use super::{Cx, Handle};
use crate::object::{Closure, Header, KIND_CLOSURE};
use crate::opcode::{Op, a, b, c, decode};

/// The longest text ToString gives a number (`string::convert::with_number_text`), in bytes.
pub const NUMBER_TEXT_MAX: usize = 25;

/// Which difference of its two parameters a comparator returns (`Cx::difference_comparator`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Difference {
    /// `(a, b) => a - b`: the first less the second, an ascending order.
    Ascending,
    /// `(a, b) => b - a`: the second less the first, a descending order.
    Descending,
}

impl Cx {
    /// Whether a call of `f` with two numbers `x`, `y` does nothing but return `x - y` (or `y - x`),
    /// so that a sort may compute that itself instead of calling it: `f` is a closure of a
    /// function of exactly two plain parameters (no rest, default or pattern, which would give it
    /// code before its body; not a generator, an async function or a class), whose whole code is
    /// one of the sequences the compiler emits for `return a - b` / `return b - a`:
    ///
    /// ```text
    /// Sub   rD, r1, r2          (r2, r1)     (a, b) => a - b, the block-bodied arrow, a function, a method
    /// Ret   rD
    ///
    /// ToF64 r1, r1                           the same with parameters declared `f64`: each gate
    /// ToF64 r2, r2                           keeps a number's value, and `SubF` subtracts doubles
    /// SubF  rD, r1, r2          (r2, r1)     as `Sub` does
    /// Ret   rD
    /// ```
    ///
    /// The subtraction reads only the two parameters (no captured variable, no global, no `this`),
    /// and on numbers it neither raises nor runs code, so nothing the call would do is skipped.
    /// Anything else is `None`: a bound function, a native, a proxy, one more instruction, any
    /// other operand. On a value that is no number the subtraction converts it (`valueOf`, a
    /// BigInt's TypeError), and the caller calls `f` for every comparison then.
    pub fn difference_comparator(&mut self, f: &Handle) -> Option<Difference> {
        let v = f.raw();
        unsafe {
            if !v.is_object() || (*v.ptr::<Header>()).kind != KIND_CLOSURE {
                return None;
            }
            let cl = v.ptr::<Closure>();
            let p = (*cl).proto.as_ref()?;
            // A plain function (`CTOR`) runs its code as an arrow does when it is called.
            if p.nparams != 2 || p.rest || p.flags & !crate::func::CTOR != 0 || p.sig.is_some() || (*cl).code != p.code.as_ptr() {
                return None;
            }
            difference_of(&p.code)
        }
    }

    /// Lends `f` the text ToString gives the number `v` (ASCII, at most `NUMBER_TEXT_MAX` bytes),
    /// made on the stack: what the default order of `sort` compares, without a string per number.
    /// `None` when `v` is no number.
    #[inline(always)]
    pub fn with_number_text<R>(&mut self, v: &Handle, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        crate::string::convert::with_number_text(v.raw(), f)
    }
}

/// The difference a function's code computes of R1 and R2 (its parameters), when the code is one
/// of `Cx::difference_comparator`'s sequences.
fn difference_of(code: &[u32]) -> Option<Difference> {
    let is = |w: u32, op: Op| decode(w) == Some(op);
    let (sub, ret) = match *code {
        [sub, ret] if is(sub, Op::Sub) => (sub, ret),
        [g1, g2, sub, ret] if is(g1, Op::ToF64) && (a(g1), b(g1)) == (1, 1) && is(g2, Op::ToF64) && (a(g2), b(g2)) == (2, 2) && is(sub, Op::SubF) => {
            (sub, ret)
        }
        _ => return None,
    };
    if !is(ret, Op::Ret) || a(ret) != a(sub) {
        return None;
    }
    match (b(sub), c(sub)) {
        (1, 2) => Some(Difference::Ascending),
        (2, 1) => Some(Difference::Descending),
        _ => None,
    }
}
