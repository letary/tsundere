//! Declared types (`f64` / `i32` on `let` / `const`, parameters and results; docs/language.md,
//! "Declared types") are proven by the compiler, so a typed register always holds that
//! representation (a raw double / an int32-tagged value) and typed code runs the unchecked
//! opcodes. This module owns the static type of an expression (`ety`, found without compiling
//! it), the checked flows into typed places (`texpr_to`), the gates and the code for typed
//! operands. The rules:
//!
//! - A value flows into a typed place as it is if it has that type, widens (`i32` -> `f64`) or is a
//!   literal that fits. Anything else is converted there, as its gate would (`f64(x)` / `i32(x)`:
//!   `+x`, `x | 0`), with none written (`texpr_to`, `table::Implied`): the source's own compile
//!   and its check convert, and the check hands each conversion to the bundler, which writes the
//!   gate into the module; the linked tree's lenient compile never converts on its own, so a flow
//!   of another kind there drops the type. A literal that is no number stays an error (`slip`).
//! - Arithmetic on typed operands is `f64` (JS computes in doubles); `i32(a + b)`, `i32(a - b)`,
//!   `i32(a * b)`, and the same into an `i32` place, wrap exactly like `| 0`. An `i32`'s `++` /
//!   `--` is the checked step whether a loop proves it or not (a RangeError if it overflows). An `i32` result is proved without a wrap for the step of
//!   a loop counter (`counter`) and for `a + b`, `a - b`, `a * b` of int32 operands whose ranges
//!   (`range_of`: literals, `length`s, a proved counter in its loop, a constant's initialiser) keep
//!   the result in the int32 range: it is computed with the wrapping instruction, which no
//!   overflow reaches.
//! - A bitwise operator converts an `f64` operand as JS does (ToInt32): `x | 0` of an `f64` is an
//!   `i32`, the bit operator's own `i32(x)`; in a converting tree a dynamic one too, when the other
//!   operand runs no code (`bin_type`).
//! - A tree of guarded reads or a numeric call flows into a typed place with its reads converting
//!   on a miss (`texpr_to`, `convert`): a typed local's, a typed argument, a typed result.
//! - `c ? a : b` flows into a typed place branch by branch, each checked as a value of its own, and
//!   is typed as an operand when both branches are (`i32` and `f64` make an `f64`); a comma
//!   expression has the type of its last part. (What a minifier makes of `if (c) return a;
//!   return b;` and of statements before a `return`.) `&&` and `||` stay dynamic: they give their
//!   test's value.
//!
//! Two more rules make the types sound; each is kept where it is enforced: a typed binding is
//! never read before its declaration has run (`scope`), and a function with typed parameters or
//! result is only called directly by name, with exactly its parameters (`stmt`), or converts its
//! typed parameters at its entry (`objects::gated`).
//!
//! A type comes from an annotation or from a bundler's table (`table`), which every rule treats
//! alike; an error of a rule goes through `type_error` / `type_note`, which name the table's
//! entries it is about.

use tsundere_core::Value;
use tsundere_core::opcode::{Op, enc_abc, typed};
use tsundere_core::number::to_int32;
use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast::*;

use super::expr::{assigns_to, const_num, unparen};
use super::scope::{Binding, Resolved};
use super::{Compiler, R};

/// A declared type (docs/language.md, "Declared types"). `Dyn` is everything else, on the generic
/// path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Ty {
    Dyn,
    F64,
    I32,
}

impl Ty {
    /// The VM's name for the type (`tsundere_core::Ty`).
    pub(super) fn to_vm(self) -> tsundere_core::Ty {
        match self {
            Ty::Dyn => tsundere_core::Ty::Dyn,
            Ty::F64 => tsundere_core::Ty::F64,
            Ty::I32 => tsundere_core::Ty::I32,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Ty::Dyn => "dynamic",
            Ty::F64 => "f64",
            Ty::I32 => "i32",
        }
    }
}

/// The static type of an expression. A numeric literal, or arithmetic on literals only, adapts to
/// where it is used, so it keeps its value.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum ETy {
    Dyn,
    F64,
    I32,
    Lit(f64),
}

impl From<Ty> for ETy {
    fn from(t: Ty) -> ETy {
        match t {
            Ty::Dyn => ETy::Dyn,
            Ty::F64 => ETy::F64,
            Ty::I32 => ETy::I32,
        }
    }
}

/// The declared types of a function's parameters and result (`Compiler::sig_of`), with the
/// table's entries each came from (`table`).
#[derive(Clone)]
pub(super) struct Sig {
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
    pub(super) param_keys: Vec<Option<BytePos>>,
    pub(super) ret_key: Option<BytePos>,
}

impl Sig {
    /// The signature of a typed function a checked module imports (`check`): it has no entries
    /// of the table, which blames the module's own.
    pub(super) fn of_import(s: &super::Signature) -> Sig {
        let ty = |t: Option<super::NumType>| t.map_or(Ty::Dyn, |t| t.ty());
        Sig { params: s.params.iter().map(|t| ty(*t)).collect(), ret: ty(s.result), param_keys: vec![None; s.params.len()], ret_key: None }
    }

    /// Every entry of the table the signature has a type by.
    pub(super) fn keys(&self) -> Vec<BytePos> {
        self.param_keys.iter().flatten().copied().chain(self.ret_key).collect()
    }

    pub(super) fn typed(&self) -> bool {
        self.ret != Ty::Dyn || self.params.iter().any(|t| *t != Ty::Dyn)
    }

    /// The signature a typed function's `Proto` carries (`tsundere_core::Sig`).
    pub(super) fn to_vm(&self) -> tsundere_core::Sig {
        tsundere_core::Sig { params: self.params.iter().map(|t| t.to_vm()).collect(), ret: self.ret.to_vm() }
    }
}

/// A literal that is no number (`"a"`, `{}`, `() => 1`) where a number is declared: the author's
/// slip, an error whatever converts.
pub(super) fn slip(e: &Expr) -> bool {
    matches!(
        unparen(e),
        Expr::Lit(Lit::Str(_) | Lit::Bool(_) | Lit::Null(_) | Lit::Regex(_) | Lit::BigInt(_)) | Expr::Tpl(_) | Expr::Object(_) | Expr::Array(_) | Expr::Arrow(_) | Expr::Fn(_) | Expr::Class(_)
    )
}

/// `f64` / `i32` as a type annotation: a reference to that name, no import resolution.
pub(super) fn ann_ty(ann: Option<&TsTypeAnn>) -> Ty {
    if let Some(ann) = ann
        && let TsType::TsTypeRef(r) = &*ann.type_ann
        && r.type_params.is_none()
        && let TsEntityName::Ident(id) = &r.type_name
    {
        return match id.sym.as_str() {
            "f64" => Ty::F64,
            "i32" => Ty::I32,
            _ => Ty::Dyn,
        };
    }
    Ty::Dyn
}

/// A typed cell or slot starts with this value instead of `undefined`.
pub(super) fn zero(ty: Ty) -> Value {
    if ty == Ty::F64 { Value::number(0.0) } else { Value::int(0) }
}

/// `n` as an int32 literal: an integer in range, not -0.
pub(super) fn int_lit(n: f64) -> Option<i32> {
    let v = Value::literal(n);
    v.is_int().then(|| v.as_int())
}

/// `x op y` on two literals, as JS computes it.
pub(super) fn fold(op: BinaryOp, x: f64, y: f64) -> Option<f64> {
    use BinaryOp::*;
    let (a, b) = (to_int32(x), to_int32(y));
    Some(match op {
        Add => x + y,
        Sub => x - y,
        Mul => x * y,
        Div => x / y,
        Mod => x % y,
        BitAnd => (a & b) as f64,
        BitOr => (a | b) as f64,
        BitXor => (a ^ b) as f64,
        LShift => a.wrapping_shl(b as u32) as f64,
        RShift => a.wrapping_shr(b as u32) as f64,
        ZeroFillRShift => (a as u32).wrapping_shr(b as u32) as f64,
        _ => return None,
    })
}

/// The type of `c ? a : b` as an operand, from its branches' (`a` / `b`): both typed, the wider one
/// (a literal adapts to the other branch). Two literals have no one type.
fn cond_ty(a: ETy, b: ETy) -> ETy {
    let fits_i32 = |n: f64| int_lit(n).is_some();
    match (a, b) {
        (ETy::F64, ETy::F64 | ETy::I32 | ETy::Lit(_)) | (ETy::I32 | ETy::Lit(_), ETy::F64) => ETy::F64,
        (ETy::I32, ETy::I32) => ETy::I32,
        (ETy::I32, ETy::Lit(n)) | (ETy::Lit(n), ETy::I32) => if fits_i32(n) { ETy::I32 } else { ETy::F64 },
        _ => ETy::Dyn,
    }
}

/// The type of `l op r`: arithmetic on typed operands is an `f64` (JS computes in doubles), a
/// bitwise operator gives an `i32` (`>>>` an `f64`: it can pass 2^31), literals fold.
pub(super) fn bin_ty(op: BinaryOp, l: ETy, r: ETy) -> ETy {
    use BinaryOp::*;
    let arith = matches!(op, Add | Sub | Mul | Div | Mod);
    if !arith && !matches!(op, BitAnd | BitOr | BitXor | LShift | RShift | ZeroFillRShift) {
        return ETy::Dyn;
    }
    match (l, r) {
        (ETy::Dyn, _) | (_, ETy::Dyn) => ETy::Dyn,
        (ETy::Lit(x), ETy::Lit(y)) => fold(op, x, y).map_or(ETy::Dyn, ETy::Lit),
        _ if arith || op == ZeroFillRShift => ETy::F64,
        _ => ETy::I32,
    }
}

/// The int32 range.
pub(super) const I32_RANGE: (i64, i64) = (i32::MIN as i64, i32::MAX as i64);

/// Whether a range lies in the int32 range.
pub(super) fn fits_i32(r: (i64, i64)) -> bool {
    r.0 >= I32_RANGE.0 && r.1 <= I32_RANGE.1
}

/// An integer-valued operand: an `i32` or an int32 literal.
fn int_like(t: ETy) -> bool {
    match t {
        ETy::I32 => true,
        ETy::Lit(n) => int_lit(n).is_some(),
        _ => false,
    }
}

impl Compiler {
    /// The static type of `e`, without compiling it.
    pub(super) fn ety(&self, e: &Expr) -> ETy {
        if let Some(n) = self.num_of(e) {
            return ETy::Lit(n);
        }
        // In a region's typed code, a guarded field read has its field's kind (`structs`); in a
        // converting tree (`convert`), the kind it is read as.
        if self.spec.is_some() {
            if let Some(g) = self.guard_of(e) {
                return g.kind.into();
            }
            if let Some(g) = self.elem_of(e) {
                return g.kind.into();
            }
            if self.spec_math(e).is_some() {
                return ETy::F64;
            }
        } else if self.conv_view {
            if let Some(t) = self.conv_read_ty(e) {
                return t.into();
            }
            if let Some(t) = self.numeric_call(e) {
                return t.into();
            }
        }
        match unparen(e) {
            Expr::Ident(id) => self.var_ty(id.sym.as_str()).into(),
            Expr::Bin(b) => self.bin_type(b, self.ety(&b.left), self.ety(&b.right)),
            // `~x` of a dynamic `x` is no int32 even in a converting tree: `~1n` is -2n.
            Expr::Unary(u) => match (u.op, self.ety(&u.arg)) {
                (_, ETy::Dyn) => ETy::Dyn,
                (UnaryOp::Minus, ETy::Lit(n)) => ETy::Lit(-n),
                (UnaryOp::Minus, _) => ETy::F64,
                (UnaryOp::Tilde, ETy::Lit(n)) => ETy::Lit(!to_int32(n) as f64),
                (UnaryOp::Tilde, _) => ETy::I32,
                _ => ETy::Dyn,
            },
            Expr::Call(c) => match self.gate(c) {
                Some(t) => t.into(),
                None => match self.typed_callee(c) {
                    Some((_, sig)) => sig.ret.into(),
                    None => self.host_call_ty(c).map_or(ETy::Dyn, ETy::from),
                },
            },
            Expr::Assign(a) => match &a.left {
                AssignTarget::Simple(SimpleAssignTarget::Ident(id)) => self.var_ty(id.id.sym.as_str()).into(),
                _ => ETy::Dyn,
            },
            Expr::Update(u) => match unparen(&u.arg) {
                Expr::Ident(id) => self.var_ty(id.sym.as_str()).into(),
                _ => ETy::Dyn,
            },
            Expr::Cond(c) => cond_ty(self.ety(&c.cons), self.ety(&c.alt)),
            // Not a literal's type: the parts before it run.
            Expr::Seq(s) => match self.ety(s.exprs.last().unwrap()) {
                ETy::Lit(_) => ETy::Dyn,
                t => t,
            },
            _ => ETy::Dyn,
        }
    }

    /// The type of `b` from its operands' (`lt`, `rt`): `bin_ty`'s, but `a + b`, `a - b`, `a * b` of
    /// int32 operands whose result's range is an int32's is an `i32` (`range_of`).
    pub(super) fn bin_type(&self, b: &BinExpr, lt: ETy, rt: ETy) -> ETy {
        use BinaryOp::*;
        // In a converting tree a bitwise operator converts a dynamic operand as it always does
        // (ToInt32, which is `i32(x)`), when the other runs no code: that one is a number, so a
        // BigInt is the TypeError of mixing the two either way.
        if self.conv_view
            && matches!(b.op, BitAnd | BitOr | BitXor | LShift | RShift | ZeroFillRShift)
            && ((lt == ETy::Dyn) != (rt == ETy::Dyn))
        {
            return if b.op == ZeroFillRShift { ETy::F64 } else { ETy::I32 };
        }
        let t = bin_ty(b.op, lt, rt);
        if t == ETy::F64
            && matches!(b.op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
            && int_like(lt)
            && int_like(rt)
            && self.bin_range(b).is_some_and(fits_i32)
            && (b.op != BinaryOp::Mul || self.no_negative_zero(b))
        {
            return ETy::I32;
        }
        t
    }

    /// Whether a product of int32s cannot be -0 (a zero times a negative is one, which no int32
    /// holds): both factors non-negative, or neither of them zero.
    fn no_negative_zero(&self, b: &BinExpr) -> bool {
        let (Some(l), Some(r)) = (self.range_of(&b.left), self.range_of(&b.right)) else { return false };
        let zero = |r: (i64, i64)| r.0 <= 0 && r.1 >= 0;
        (l.0 >= 0 && r.0 >= 0) || (!zero(l) && !zero(r))
    }

    /// The range of the integer `e` is, when its leaves are integers whose ranges are known: int32
    /// literals, an `i32` variable (its own range, else the int32 range), a constant whose
    /// initialiser has one (an `f64` too: `h - 1`), a `length` (below `MAX_LENGTH`, the engine's
    /// limit for arrays, typed arrays and strings), and `+`, `-`, `*`, `-x`, `&` with a non-negative
    /// mask, `>>` by a literal, `| 0`, a gate `i32(x)` of them.
    pub(super) fn range_of(&self, e: &Expr) -> Option<(i64, i64)> {
        if let Some(n) = self.num_of(e) {
            return int_lit(n).map(|k| (k as i64, k as i64));
        }
        match unparen(e) {
            Expr::Ident(id) => {
                let (l, _) = self.find(id.sym.as_str())?;
                if self.is_typed_fn(l.b) {
                    return None;
                }
                match l.ty {
                    Ty::I32 => Some(l.inf.range.unwrap_or(I32_RANGE)),
                    _ => l.inf.range,
                }
            }
            Expr::Member(m) if matches!(&m.prop, MemberProp::Ident(f) if f.sym == "length") => Some((0, tsundere_core::MAX_LENGTH as i64 - 1)),
            Expr::Bin(b) => self.bin_range(b),
            Expr::Unary(u) if u.op == UnaryOp::Minus => self.range_of(&u.arg).map(|(lo, hi)| (-hi, -lo)),
            Expr::Unary(u) if u.op == UnaryOp::Tilde => {
                let (lo, hi) = self.range_of(&u.arg).filter(|r| fits_i32(*r)).unwrap_or(I32_RANGE);
                Some((-hi - 1, -lo - 1))
            }
            Expr::Call(c) if self.gate(c) == Some(Ty::I32) => Some(self.range_of(&c.args[0].expr).filter(|r| fits_i32(*r)).unwrap_or(I32_RANGE)),
            Expr::Cond(c) => {
                let (a, b) = (self.range_of(&c.cons)?, self.range_of(&c.alt)?);
                Some((a.0.min(b.0), a.1.max(b.1)))
            }
            Expr::Seq(s) => self.range_of(s.exprs.last().unwrap()),
            _ => None,
        }
    }

    /// `range_of` of a binary operation.
    fn bin_range(&self, b: &BinExpr) -> Option<(i64, i64)> {
        use BinaryOp::*;
        // Ranges are kept within 2^53 either way, so every product below fits an i128.
        const CAP: i128 = 1 << 53;
        let clamp = |lo: i128, hi: i128| (lo >= -CAP && hi <= CAP).then_some((lo as i64, hi as i64));
        match b.op {
            Add | Sub | Mul => {
                let (l, r) = (self.range_of(&b.left)?, self.range_of(&b.right)?);
                let (a, bb, c, d) = (l.0 as i128, l.1 as i128, r.0 as i128, r.1 as i128);
                match b.op {
                    Add => clamp(a + c, bb + d),
                    Sub => clamp(a - d, bb - c),
                    _ => {
                        let p = [a * c, a * d, bb * c, bb * d];
                        clamp(*p.iter().min().unwrap(), *p.iter().max().unwrap())
                    }
                }
            }
            // ToInt32 of a value in the int32 range is the value; a non-negative mask bounds the
            // result whatever the other side is.
            BitAnd => {
                let side = |e: &Expr| self.range_of(e).filter(|r| fits_i32(*r));
                match (side(&b.left), side(&b.right)) {
                    (Some(l), Some(r)) if l.0 >= 0 && r.0 >= 0 => Some((0, l.1.min(r.1))),
                    (Some(m), _) | (_, Some(m)) if m.0 >= 0 => Some((0, m.1)),
                    _ => Some(I32_RANGE),
                }
            }
            BitOr if self.num_of(&b.right) == Some(0.0) => Some(self.range_of(&b.left).filter(|r| fits_i32(*r)).unwrap_or(I32_RANGE)),
            RShift => match (self.range_of(&b.left).filter(|r| fits_i32(*r)), self.num_of(&b.right)) {
                (Some((lo, hi)), Some(k)) if (0.0..32.0).contains(&k) && k.fract() == 0.0 => Some((lo >> k as u32, hi >> k as u32)),
                _ => Some(I32_RANGE),
            },
            BitOr | BitXor | LShift => Some(I32_RANGE),
            _ => None,
        }
    }

    /// `f64(x)` / `i32(x)`, the gates, called with one argument: the name bound to nothing, or
    /// the module-level function a bundler's table names as a gate (`table`), whatever its name.
    pub(super) fn gate(&self, c: &CallExpr) -> Option<Ty> {
        let Callee::Expr(callee) = &c.callee else { return None };
        let Expr::Ident(id) = unparen(callee) else { return None };
        if c.args.len() != 1 || c.args[0].spread.is_some() {
            return None;
        }
        match self.find(id.sym.as_str()) {
            Some((l, _)) => match l.b {
                Binding::Slot(s) => self.gates.get(&s).copied(),
                _ => None,
            },
            None => match id.sym.as_str() {
                "f64" => Some(Ty::F64),
                "i32" => Some(Ty::I32),
                _ => None,
            },
        }
    }

    /// The slot and signature of a call's callee when it is a typed module-level function.
    pub(super) fn typed_callee(&self, c: &CallExpr) -> Option<(usize, &Sig)> {
        let Callee::Expr(callee) = &c.callee else { return None };
        let Expr::Ident(id) = unparen(callee) else { return None };
        match self.find(id.sym.as_str())?.0.b {
            Binding::Slot(s) => self.sigs.get(&s).map(|sig| (s, sig)),
            _ => None,
        }
    }

    /// Compiles `e` into `dst` for a place of type `want` (`F64` / `I32`), or rejects the flow: the
    /// value must have that type, widen to it (`i32` -> `f64`) or be a literal that fits. `blame`:
    /// the table's entries the place has its type by. A rejected flow that the compile goes on
    /// after (`type_note`) is compiled untyped.
    /// `dst = e` for an argument of a typed function's call: as `texpr_to`, but a value of no
    /// number type, or an `f64` for an `i32` parameter, is converted as the parameter's gate
    /// converts it (`f64(x)`, `i32(x)`), where a typed place asks for the gate to be written. A
    /// method declared with the same parameters converts what it is given at its entry, so the
    /// caller of a typed function writes what the caller of a method does: a function a library
    /// declares typed takes its users' values as they are.
    pub(super) fn targ_to(&mut self, e: &Expr, dst: usize, want: Ty, place: &str, blame: &[BytePos]) -> R<()> {
        if !slip(e) && !matches!(unparen(e), Expr::Cond(_) | Expr::Seq(_)) {
            let mut et = self.ety(e);
            if et == ETy::Dyn && self.may_convert() {
                self.conv_view = true;
                et = self.ety(e);
                self.conv_view = false;
            }
            if et == ETy::Dyn || (et == ETy::F64 && want == Ty::I32) {
                return self.as_written_then(e, dst, if want == Ty::I32 { Op::ToI32 } else { Op::ToF64 });
            }
        }
        self.texpr_to(e, dst, want, place, blame)
    }

    pub(super) fn texpr_to(&mut self, e: &Expr, dst: usize, want: Ty, place: &str, blame: &[BytePos]) -> R<()> {
        match unparen(e) {
            // Branch by branch; the parts before the last.
            Expr::Cond(c) => return self.typed_cond(c, dst, want, place, blame),
            Expr::Seq(s) => {
                let (last, first) = s.exprs.split_last().unwrap();
                for e in first {
                    self.position(e.span().lo);
                    self.discard(e)?;
                }
                self.position(last.span().lo);
                return self.texpr_to(last, dst, want, place, blame);
            }
            _ => {}
        }
        let et = self.ety(e);
        // A tree of guarded reads or a numeric call (`convert`): typed, its reads converting.
        if et == ETy::Dyn && self.may_convert() {
            self.conv_view = true;
            if self.ety(e) != ETy::Dyn {
                let r = self.texpr_to(e, dst, want, place, blame);
                self.conv_view = false;
                return r;
            }
            self.conv_view = false;
        }
        // A lone read of a field declared `i32` into an `i32` place (`get count(): i32 { return
        // this._count }`): the read gives a double only because its miss converts what an object
        // that is not the instance holds; `i32(x)` of it is what the field's declaration says.
        if want == Ty::I32 && et == ETy::F64 && self.spec.is_none() && self.guard_of(e).is_some_and(|g| g.kind == Ty::I32) {
            return self.as_written_then(e, dst, Op::ToI32);
        }
        match (et, want) {
            (ETy::Lit(n), Ty::F64) => self.load_val(dst, Value::number(n))?,
            (ETy::Lit(n), _) => match int_lit(n) {
                Some(i) => self.load_val(dst, Value::int(i))?,
                None => {
                    self.type_note(e.span(), &format!("{place} is i32, but this literal is not an int32"), blame.to_vec())?;
                    self.load_val(dst, Value::number(n))?;
                }
            },
            (ETy::F64, Ty::F64) | (ETy::I32, Ty::I32) => self.expr_to(e, dst)?,
            (ETy::I32, Ty::F64) => {
                let m = self.mark();
                let r = self.expr_any(e)?;
                self.emit(enc_abc(Op::WToF, dst as u32, r as u32, 0));
                self.release(m);
            }
            // No gate written: the place's own (`Implied`). An `f64` into an `i32` place is
            // `i32(x)`, int32 arithmetic the wrapping instruction; any other value is converted
            // as written (`+x`, `x | 0`).
            _ if self.table.implies() && !slip(e) => {
                self.table.imply(e.span(), want, false);
                match self.wrapping(e).filter(|_| et == ETy::F64) {
                    Some((b, op)) => {
                        let m = self.mark();
                        self.emit_wrapping(b, op, dst)?;
                        self.release(m);
                    }
                    None => self.as_written_then(e, dst, if want == Ty::I32 { Op::ToI32 } else { Op::ToF64 })?,
                }
            }
            _ => {
                let msg = match self.wrapping(e) {
                    _ if et == ETy::Dyn => {
                        format!("{place} is {0}, but this value is dynamic: convert it with {0}(x)", want.name())
                    }
                    Some((b, _)) => {
                        let op = b.op.as_str();
                        format!("{place} is i32, but i32 {op} i32 is an f64 (it can overflow): write i32(a {op} b)")
                    }
                    None => format!("{place} is i32, but this value is an f64: convert it with i32(x)"),
                };
                self.type_note(e.span(), &msg, blame.to_vec())?;
                self.expr_to(e, dst)?;
            }
        }
        Ok(())
    }

    /// `dst = c ? a : b` for a place of type `want`: each branch flows into it (`texpr_to`). As an
    /// operand (`expr_to`), `want` is the type `ety` gives it. Written through a temporary when
    /// `dst` is a variable, as the untyped form is.
    pub(super) fn typed_cond(&mut self, c: &CondExpr, dst: usize, want: Ty, place: &str, blame: &[BytePos]) -> R<()> {
        let m = self.mark();
        let t = if self.is_local_reg(dst) { self.alloc(1, c.span)? } else { dst };
        let jf = self.cond(&c.test, false)?;
        self.texpr_to(&c.cons, t, want, place, blame)?;
        let j = self.jmp();
        let here = self.here();
        self.patch_all(jf, here)?;
        self.texpr_to(&c.alt, t, want, place, blame)?;
        let here = self.here();
        self.patch(j, here)?;
        self.mov(dst, t);
        self.release(m);
        Ok(())
    }

    /// `texpr_to` into the register that holds the value: a variable of exactly that type is
    /// used as it is (`expr_any`).
    pub(super) fn texpr_any(&mut self, e: &Expr, want: Ty, place: &str, blame: &[BytePos]) -> R<usize> {
        if let Expr::Ident(id) = unparen(e)
            && self.var_ty(id.sym.as_str()) == want
        {
            return self.expr_any(e);
        }
        let t = self.alloc(1, e.span())?;
        self.texpr_to(e, t, want, place, blame)?;
        Ok(t)
    }

    /// A register holding the typed `e` (of type `t`) as a double: an i32 is widened, a literal
    /// loaded. `then`: an operand evaluated after this one, which may assign it.
    pub(super) fn f64_reg(&mut self, e: &Expr, t: ETy, then: Option<&Expr>) -> R<usize> {
        match t {
            ETy::Lit(n) => {
                let r = self.alloc(1, e.span())?;
                self.load_val(r, Value::number(n))?;
                Ok(r)
            }
            ETy::I32 => {
                let x = self.expr_any(e)?;
                let r = self.alloc(1, e.span())?;
                self.emit(enc_abc(Op::WToF, r as u32, x as u32, 0));
                Ok(r)
            }
            ETy::F64 => match then {
                Some(then) => self.operand(e, then),
                None => self.expr_any(e),
            },
            ETy::Dyn => unreachable!("a dynamic operand in typed code"),
        }
    }

    /// A register holding the typed `e` (of type `t`) as an int32; a literal is loaded as JS's
    /// ToInt32 of it, an f64 converted as a bitwise operator converts it (`ToI32`). `then` as in
    /// `f64_reg`.
    pub(super) fn i32_reg(&mut self, e: &Expr, t: ETy, then: Option<&Expr>) -> R<usize> {
        match t {
            ETy::Lit(n) => {
                let r = self.alloc(1, e.span())?;
                self.load_val(r, Value::int(to_int32(n)))?;
                Ok(r)
            }
            ETy::I32 => match then {
                Some(then) => self.operand(e, then),
                None => self.expr_any(e),
            },
            // An f64, or a dynamic operand of a bitwise operator in a converting tree (`bin_type`).
            ETy::F64 | ETy::Dyn => {
                debug_assert!(t == ETy::F64 || self.conv_view, "a dynamic operand in typed code");
                // A bitwise operand has the same ToInt32 boundary as an explicit i32 gate.
                if t == ETy::F64 && let Some((b, op)) = self.wrapping(e) {
                    let dst = self.alloc(1, e.span())?;
                    let m = self.mark();
                    self.emit_wrapping(b, op, dst)?;
                    self.release(m);
                    return Ok(dst);
                }
                let x = match then {
                    Some(then) => self.operand(e, then)?,
                    None => self.expr_any(e)?,
                };
                let r = self.alloc(1, e.span())?;
                self.emit(enc_abc(Op::ToI32, r as u32, x as u32, 0));
                Ok(r)
            }
        }
    }

    /// `dst = left op right` when `bin_ty` gives it a type (`F64` / `I32`, not a literal).
    pub(super) fn typed_bin(&mut self, b: &BinExpr, dst: usize) -> R<()> {
        use BinaryOp::*;
        let m = self.mark();
        let (mut left, mut right) = (&*b.left, &*b.right);
        // `k op x` is `x op k` for a commutative operator: the constant form. A literal has no
        // effects, so the order of evaluation does not change.
        if matches!(b.op, Add | Mul | BitAnd | BitOr | BitXor) && matches!(self.ety(left), ETy::Lit(_)) {
            (left, right) = (right, left);
        }
        let (lt, rt) = (self.ety(left), self.ety(right));
        // A sum, difference or product of int32s whose range is proved (`bin_type`): the wrapping
        // instruction, which no overflow reaches.
        if matches!(b.op, Add | Sub | Mul) && self.bin_type(b, lt, rt) == ETy::I32 {
            // A small literal added or taken: the immediate form (no overflow to report).
            if let (Add | Sub, ETy::Lit(k)) = (b.op, rt)
                && let Some(k) = int_lit(k).filter(|k| (-128..=127).contains(k))
                && lt == ETy::I32
            {
                let l = self.expr_any(left)?;
                let o = if b.op == Add { Op::AddIW } else { Op::SubIW };
                self.emit(enc_abc(o, dst as u32, l as u32, k as u8 as u32));
                self.release(m);
                return Ok(());
            }
            let o = match b.op {
                Add => Op::AddWrap,
                Sub => Op::SubWrap,
                _ => Op::MulWrap,
            };
            let l = self.i32_reg(left, lt, Some(right))?;
            let r = self.i32_reg(right, rt, None)?;
            self.emit(enc_abc(o, dst as u32, l as u32, r as u32));
            self.release(m);
            return Ok(());
        }
        let bits = !matches!(b.op, Add | Sub | Mul | Div | Mod);
        // `x | 0`: the operand converted is the value (ToInt32).
        if b.op == BitOr && self.num_of(right) == Some(0.0) && lt != ETy::I32 {
            let l = self.i32_reg(left, lt, None)?;
            self.mov(dst, l);
            self.release(m);
            return Ok(());
        }
        // With one known number the generic bitwise instruction already yields an
        // int32 (or throws), which the verifier tracks. Let it convert the dynamic
        // operand in place, after evaluating both sides. >>> needs a double result.
        if bits && b.op != ZeroFillRShift && (lt == ETy::Dyn || rt == ETy::Dyn) {
            let l = self.operand(left, right)?;
            self.binary(b.op, l, right, dst, b.span)?;
            self.release(m);
            return Ok(());
        }
        let (l, lt) = match lt {
            ETy::Lit(_) | ETy::F64 | ETy::Dyn if bits => (self.i32_reg(left, lt, Some(right))?, ETy::I32),
            ETy::Lit(_) => (self.f64_reg(left, lt, None)?, ETy::F64),
            _ => (self.operand(left, right)?, lt),
        };
        self.typed_op(b.op, l, lt, right, rt, dst, b.span)?;
        self.release(m);
        Ok(())
    }

    /// `dst = R[l] op right` on typed operands; `lt` is the type of R[l] (`F64` / `I32`). The
    /// caller owns the mark.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn typed_op(&mut self, op: BinaryOp, l: usize, lt: ETy, right: &Expr, rt: ETy, dst: usize, span: Span) -> R<()> {
        use BinaryOp::*;
        let (rr, rk) = match op {
            Add => (Op::Add, Op::AddK),
            Sub => (Op::Sub, Op::SubK),
            Mul => (Op::Mul, Op::MulK),
            Div => (Op::Div, Op::DivK),
            Mod => (Op::Mod, Op::ModK),
            BitAnd => (Op::BitAnd, Op::BitAnd),
            BitOr => (Op::BitOr, Op::BitOr),
            BitXor => (Op::BitXor, Op::BitXor),
            LShift => (Op::Shl, Op::Shl),
            RShift => (Op::Shr, Op::Shr),
            ZeroFillRShift => (Op::UShr, Op::UShr),
            _ => return Err(self.err(span, "binary operator is not supported yet")),
        };
        if !matches!(op, Add | Sub | Mul | Div | Mod) {
            // An f64 operand is converted as the operator converts it (ToInt32).
            let l = if lt == ETy::F64 {
                let t = self.alloc(1, span)?;
                self.emit(enc_abc(Op::ToI32, t as u32, l as u32, 0));
                t
            } else {
                l
            };
            let r = self.i32_reg(right, rt, None)?;
            // `>>>` can pass 2^31: its result is a double.
            let o = if op == ZeroFillRShift { Op::UShrW } else { typed(rr, false).unwrap() };
            self.emit(enc_abc(o, dst as u32, l as u32, r as u32));
            return Ok(());
        }
        // Arithmetic is in doubles. int32 / int32 has a form of its own, which yields a double.
        if op == Div && lt == ETy::I32 && rt == ETy::I32 {
            let r = self.expr_any(right)?;
            self.emit(enc_abc(typed(rr, false).unwrap(), dst as u32, l as u32, r as u32));
            return Ok(());
        }
        let l = if lt == ETy::I32 {
            let t = self.alloc(1, span)?;
            self.emit(enc_abc(Op::WToF, t as u32, l as u32, 0));
            t
        } else {
            l
        };
        // A literal, or a module's `f64` constant (`num_value`: typed as its binding).
        let konst = match rt {
            ETy::Lit(n) => Some(n),
            ETy::F64 => self.num_value(right).map(|(n, _)| n),
            _ => None,
        };
        if let Some(n) = konst
            && let Some(k) = self.kidx8v(Value::number(n))
        {
            self.emit(enc_abc(typed(rk, true).unwrap(), dst as u32, l as u32, k as u32));
            return Ok(());
        }
        let r = self.f64_reg(right, rt, None)?;
        self.emit(enc_abc(typed(rr, true).unwrap(), dst as u32, l as u32, r as u32));
        Ok(())
    }

    /// `i32(a + b)`, `i32(a - b)`, `i32(a * b)` on int32 operands (an int32 literal counts, two
    /// literals fold): the wrapping instruction, exactly `(a op b) | 0`.
    fn wrapping<'a>(&self, e: &'a Expr) -> Option<(&'a BinExpr, Op)> {
        let Expr::Bin(b) = unparen(e) else { return None };
        let o = match b.op {
            BinaryOp::Add => Op::AddWrap,
            BinaryOp::Sub => Op::SubWrap,
            BinaryOp::Mul => Op::MulWrap,
            _ => return None,
        };
        // Some(true): an int32 literal.
        let int = |t: ETy| match t {
            ETy::I32 => Some(false),
            ETy::Lit(n) => int_lit(n).map(|_| true),
            _ => None,
        };
        match (int(self.ety(&b.left))?, int(self.ety(&b.right))?) {
            (true, true) => None,
            _ => Some((b, o)),
        }
    }

    fn emit_wrapping(&mut self, b: &BinExpr, op: Op, dst: usize) -> R<()> {
        let l = self.i32_reg(&b.left, self.ety(&b.left), Some(&b.right))?;
        let r = self.i32_reg(&b.right, self.ety(&b.right), None)?;
        self.emit(enc_abc(op, dst as u32, l as u32, r as u32));
        Ok(())
    }

    /// `dst = f64(x)` / `dst = i32(x)`. A typed operand converts without a check (`f64` of an
    /// i32 widens, `i32` of an f64 is `ToI32`); a dynamic one is checked at run time.
    pub(super) fn gate_call(&mut self, c: &CallExpr, t: Ty, dst: Option<usize>) -> R<()> {
        let m = self.mark();
        let d = match dst {
            Some(d) => d,
            None => self.alloc(1, c.span)?,
        };
        let x = &*c.args[0].expr;
        // A gate of an element, `f64(a[i])`: one instruction that reads and converts (`GetNumF`),
        // whatever `a` is. Not in a region's typed code, which runs nothing a restart would repeat:
        // the guarded read is the region's (`structs`).
        if self.spec.is_none()
            && let Expr::Member(mem) = unparen(x)
            && let MemberProp::Computed(k) = &mem.prop
        {
            let obj = self.operand(&mem.obj, &k.expr)?;
            let (rr, ri) = if t == Ty::F64 { (Op::GetNumF, Op::GetNumFI) } else { (Op::GetNumW, Op::GetNumWI) };
            match self.num_of(&k.expr).filter(|n| (0.0..=127.0).contains(n) && n.fract() == 0.0) {
                Some(n) => _ = self.emit(enc_abc(ri, d as u32, obj as u32, n as u32)),
                None => {
                    let ix = self.key_any(&k.expr)?;
                    self.emit(enc_abc(rr, d as u32, obj as u32, ix as u32));
                }
            }
            self.structs.elem_reads += 1;
            self.release(m);
            return Ok(());
        }
        // A gate of a region (`structs`): its typed code needs no conversion, its miss the gate's.
        if let Some(rt) = self.region_ty(x) {
            self.region(x, d, t, rt)?;
            self.release(m);
            return Ok(());
        }
        let xt = self.ety(x);
        if let ETy::Lit(n) = xt {
            let v = if t == Ty::F64 { Value::number(n) } else { Value::int(to_int32(n)) };
            self.load_val(d, v)?;
        } else if xt == ETy::from(t) {
            self.expr_to(x, d)?;
        } else if t == Ty::I32
            && let Some((b, o)) = self.wrapping(x)
        {
            self.emit_wrapping(b, o, d)?;
        } else {
            let r = self.expr_any(x)?;
            let o = match (t, xt) {
                (Ty::F64, ETy::I32) => Op::WToF,
                (Ty::F64, _) => Op::ToF64,
                _ => Op::ToI32,
            };
            self.emit(enc_abc(o, d as u32, r as u32, 0));
        }
        self.release(m);
        Ok(())
    }

    /// Whether `e` reads a place declared to hold an int32, alone: a field declared `i32` off a
    /// predicted instance, an element of a predicted typed array of integers that fit an int32
    /// (not `Uint32Array`). A local nobody annotated that such a read starts is an `i32`
    /// (`infer`), and the read is `x | 0` of the read as written: an int32 as it is, and for what
    /// does not bear the declaration out (an object that is not the instance, an index past the
    /// end, another kind of array) 0 or a truncated number where the text has `undefined` or the
    /// number. The deviation is the declaration's (docs/language.md, "Inference").
    pub(super) fn int_read(&self, e: &Expr) -> bool {
        if self.spec.is_some() {
            return false;
        }
        if self.guard_of(e).is_some_and(|g| g.kind == Ty::I32) {
            return true;
        }
        let Expr::Member(m) = unparen(e) else { return false };
        use super::TypedArray as T;
        matches!(&m.prop, MemberProp::Computed(_))
            && self.elem_of(e).is_some()
            && matches!(self.pred_of(&m.obj), super::structs::Pred::Typed(T::Int8 | T::Uint8 | T::Uint8Clamped | T::Int16 | T::Uint16 | T::Int32))
    }

    /// `dst = e | 0` for an int32 read (`int_read`): an element is the gate's one instruction
    /// (`GetNumW`), a field the read as written and `ToI32`.
    pub(super) fn int_read_to(&mut self, e: &Expr, dst: usize) -> R<()> {
        if let Expr::Member(mem) = unparen(e)
            && let MemberProp::Computed(k) = &mem.prop
        {
            let m = self.mark();
            let obj = self.operand(&mem.obj, &k.expr)?;
            match self.num_of(&k.expr).filter(|n| (0.0..=127.0).contains(n) && n.fract() == 0.0) {
                Some(n) => _ = self.emit(enc_abc(Op::GetNumWI, dst as u32, obj as u32, n as u32)),
                None => {
                    let ix = self.key_any(&k.expr)?;
                    self.emit(enc_abc(Op::GetNumW, dst as u32, obj as u32, ix as u32));
                }
            }
            self.structs.elem_reads += 1;
            self.release(m);
            return Ok(());
        }
        self.as_written_then(e, dst, Op::ToI32)
    }

    /// Whether `e` is typed where it flows into a typed place: by its type, or as a converting tree
    /// (`convert`).
    fn flows_typed(&mut self, e: &Expr) -> bool {
        if self.ety(e) != ETy::Dyn {
            return true;
        }
        if !self.may_convert() {
            return false;
        }
        let was = core::mem::replace(&mut self.conv_view, true);
        let typed = self.ety(e) != ETy::Dyn;
        self.conv_view = was;
        typed
    }

    /// `dst = e` for a typed field a bundler wrote out as a local (`Inf::stored`) of type `ty`:
    /// a typed value as it is, any other converted as the field's write converted it.
    pub(super) fn stored_to(&mut self, e: &Expr, dst: usize, ty: Ty) -> R<()> {
        if self.flows_typed(e) {
            return self.texpr_to(e, dst, ty, "a field written out", &[]);
        }
        let m = self.mark();
        let t = self.alloc(1, e.span())?;
        self.expr_to(e, t)?;
        self.emit(enc_abc(if ty == Ty::F64 { Op::ToF64 } else { Op::ToI32 }, dst as u32, t as u32, 0));
        self.release(m);
        Ok(())
    }

    /// `dst = e` for a number's slot of kind `ty` of an object literal made in a typed layout
    /// (docs/objects.md, "Literal layouts"): a value of the kind as it is, an int32 widened, a
    /// literal as the slot holds it; any other value converted as every store into the slot
    /// converts it (`ToF64` / `ToI32`: `+x`, `x | 0`), right after it is made, before the next
    /// property's value. `name`: the property's, which an anonymous function is named after.
    pub(super) fn slot_value_to(&mut self, e: &Expr, dst: usize, ty: Ty, name: &str) -> R<()> {
        let et = self.ety(e);
        match (et, ty) {
            (ETy::Lit(n), Ty::I32) => self.load_val(dst, Value::int(to_int32(n))),
            (ETy::Lit(n), _) => self.load_val(dst, Value::number(n)),
            (ETy::F64, Ty::F64) | (ETy::I32, Ty::I32) => self.expr_to(e, dst),
            _ => {
                let m = self.mark();
                let r = if et == ETy::Dyn { self.expr_any_named(e, name)? } else { self.expr_any(e)? };
                let op = match (et, ty) {
                    (ETy::I32, _) => Op::WToF,
                    (_, Ty::I32) => Op::ToI32,
                    _ => Op::ToF64,
                };
                self.emit(enc_abc(op, dst as u32, r as u32, 0));
                self.release(m);
                Ok(())
            }
        }
    }

    /// `x = e` / `x op= e` on a typed variable: the new value must have its type. An inferred
    /// variable's flows are the inference's (`infer_to`): the right side may be a converting tree.
    pub(super) fn typed_assign(&mut self, a: &AssignExpr, op: Option<BinaryOp>, name: &str, ty: Ty, dst: Option<usize>) -> R<()> {
        let m = self.mark();
        let loc = self.resolve(name).unwrap();
        let inferred = self.find(name).is_some_and(|(l, _)| l.inf.inferred);
        let in_reg = matches!(loc, Resolved::Reg(_));
        // The value is computed in the variable's register, or in a temporary for a cell or slot.
        let r = match loc {
            Resolved::Reg(r) => r,
            _ => self.alloc(1, a.span)?,
        };
        // A typed field written out as a local takes any value, converted (`stored_to`): `x op=
        // e` of an operand that is not typed is the generic operation, then the conversion.
        let stored = self.find(name).is_some_and(|(l, _)| l.inf.stored);
        match op {
            None if inferred => self.infer_to(&a.right, r, ty)?,
            None if stored => self.stored_to(&a.right, r, ty)?,
            Some(bop) if stored && !self.flows_typed(&a.right) => {
                if !in_reg {
                    self.load_var(r, loc)?;
                }
                let t = self.alloc(1, a.span)?;
                self.binary(bop, r, &a.right, t, a.span)?;
                self.emit(enc_abc(if ty == Ty::F64 { Op::ToF64 } else { Op::ToI32 }, r as u32, t as u32, 0));
            }
            None => {
                let blame = self.blame_var(name);
                self.texpr_to(&a.right, r, ty, &format!("`{name}`"), &blame)?
            }
            Some(bop) => {
                if !in_reg {
                    self.load_var(r, loc)?;
                }
                if self.proven(a.span, loc) {
                    // A proved step by `k` (`counter`): one instruction for a small `k`.
                    let up = bop == BinaryOp::Add;
                    let k = const_num(&a.right).and_then(int_lit).unwrap_or(1);
                    if k <= 127 {
                        let o = if up { Op::AddIW } else { Op::SubIW };
                        self.emit(enc_abc(o, r as u32, r as u32, k as u32));
                    } else {
                        let t = self.alloc(1, a.span)?;
                        self.load_val(t, Value::int(k))?;
                        let o = if up { Op::AddWrap } else { Op::SubWrap };
                        self.emit(enc_abc(o, r as u32, r as u32, t as u32));
                    }
                } else {
                    // The operand may be a converting tree (`convert`), as the right side of the
                    // expanded `x = x op e` may (`texpr_to`); an inferred variable's always.
                    let conv = self.ety(&a.right) == ETy::Dyn && (inferred || self.may_convert());
                    let was = self.conv_view;
                    self.conv_view |= conv;
                    let rt = self.ety(&a.right);
                    let res = bin_ty(bop, ty.into(), rt);
                    // An i32 result widens into an f64 variable (`x |= 1`).
                    let widen = ty == Ty::F64 && res == ETy::I32;
                    if res != ty.into() && !widen && self.table.implies() {
                        // `x op= e` whose result is not the variable's type: `x = T(x op e)`
                        // (`Implied`). Int32 arithmetic wraps; an operand that is no number makes
                        // it the generic operation, then the conversion.
                        self.conv_view = was;
                        self.table.imply(a.span, ty, true);
                        let rt = self.ety(&a.right);
                        let wrap = match bop {
                            BinaryOp::Add => Some(Op::AddWrap),
                            BinaryOp::Sub => Some(Op::SubWrap),
                            BinaryOp::Mul => Some(Op::MulWrap),
                            _ => None,
                        }
                        .filter(|_| ty == Ty::I32 && (rt == ETy::I32 || matches!(rt, ETy::Lit(n) if int_lit(n).is_some())));
                        let gate = if ty == Ty::I32 { Op::ToI32 } else { Op::ToF64 };
                        let l = if in_reg && assigns_to(&a.right, name) {
                            let t = self.alloc(1, a.span)?;
                            self.mov(t, r);
                            t
                        } else {
                            r
                        };
                        match wrap {
                            Some(o) => {
                                let x = self.i32_reg(&a.right, rt, None)?;
                                self.emit(enc_abc(o, r as u32, l as u32, x as u32));
                            }
                            None if rt != ETy::Dyn && bin_ty(bop, ty.into(), rt) == ETy::F64 => {
                                let t = self.alloc(1, a.span)?;
                                self.typed_op(bop, l, ty.into(), &a.right, rt, t, a.span)?;
                                self.emit(enc_abc(gate, r as u32, t as u32, 0));
                            }
                            None => {
                                let t = self.alloc(1, a.span)?;
                                self.binary(bop, l, &a.right, t, a.span)?;
                                self.emit(enc_abc(gate, r as u32, t as u32, 0));
                            }
                        }
                    } else if res != ty.into() && !widen {
                        self.conv_view = was;
                        let o = bop.as_str();
                        let msg = match (ty, rt) {
                            (_, ETy::Dyn) => {
                                format!("`{name}` is {0}, but the operand is dynamic: convert it with {0}(x)", ty.name())
                            }
                            _ => format!(
                                "`{name}` is i32, but `{name} {o} x` is an f64 (it can overflow): write `{name} = i32({name} {o} x)`"
                            ),
                        };
                        let blame = self.blame_var(name);
                        return Err(self.type_error(a.span, &msg, blame));
                    } else {
                        let l = if in_reg && assigns_to(&a.right, name) {
                            let t = self.alloc(1, a.span)?;
                            self.mov(t, r);
                            t
                        } else {
                            r
                        };
                        let out = if widen { self.alloc(1, a.span)? } else { r };
                        let done = self.typed_op(bop, l, ty.into(), &a.right, rt, out, a.span);
                        self.conv_view = was;
                        done?;
                        if widen {
                            self.emit(enc_abc(Op::WToF, r as u32, out as u32, 0));
                        }
                    }
                }
            }
        }
        if !in_reg {
            self.store_var(loc, r)?;
        }
        if let Some(d) = dst {
            self.mov(d, r);
        }
        self.release(m);
        Ok(())
    }

    /// `R[dst] = R[src] + 1` / `- 1` (`op` is `AddI` / `SubI`) on a variable of type `ty`; an
    /// i32 one only as a proven loop counter step.
    pub(super) fn incr_ty(&mut self, op: Op, dst: usize, src: usize, ty: Ty, span: Span) -> R<()> {
        match ty {
            Ty::Dyn => self.incr(op, dst, src),
            Ty::I32 => {
                self.emit(enc_abc(typed(op, false).unwrap(), dst as u32, src as u32, 1));
            }
            Ty::F64 => {
                let (rr, rk) = if op == Op::AddI { (Op::AddF, Op::AddKF) } else { (Op::SubF, Op::SubKF) };
                match self.kidx8v(Value::number(1.0)) {
                    Some(k) => {
                        self.emit(enc_abc(rk, dst as u32, src as u32, k as u32));
                    }
                    None => {
                        let m = self.mark();
                        let t = self.alloc(1, span)?;
                        self.load_val(t, Value::number(1.0))?;
                        self.emit(enc_abc(rr, dst as u32, src as u32, t as u32));
                        self.release(m);
                    }
                }
            }
        }
        Ok(())
    }
}
