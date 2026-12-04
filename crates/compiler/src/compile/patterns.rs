//! Destructuring: array and object patterns, nested, with defaults and rest, in declarations
//! (`let` / `const` / `var`), parameters (`params`), `catch`, loop heads (`loops`) and assignment
//! expressions.
//!
//! A pattern takes its value from a register that nothing else writes while it runs (`pattern`):
//! JS evaluates the source once, then the pattern left to right. Each element is, in order: the
//! target's reference (a member's object and computed key, `member_place`), the value (an
//! iterator step, a property read), the default when the value is undefined (evaluated only
//! then), the store. An array pattern steps the VM's iterator (`IterInit` / `IterStep` /
//! `IterRest`: the same one as `for..of`, so a string yields code points and anything that is not
//! an array or a string is rejected there): a hole takes a value and drops it, the rest takes what
//! is left. An object pattern first checks that its source is not undefined or null (`ReqObj`),
//! evaluates a computed key once, and keeps every key in a register after a copy of the source
//! when there is a rest, which `ObjRest` leaves out of the copy.
//!
//! In a declaration (`Mode::Declare`) each name becomes ready (see `scope`, "The temporal dead
//! zone") as soon as its value is stored, so a default can read the names before it and throws on
//! the ones after. A `var` pattern (`Mode::Var`) stores into the function's binding (`vars`); an
//! assignment (`Mode::Assign`) is checked as `=` is: a constant or an undefined name is a compile
//! error, a name in its dead zone throws.
//!
//! Typed places: a pattern's names are dynamic (TypeScript gives the names inside a pattern no
//! annotation of their own, and one on the whole pattern cannot be `f64` / `i32`), and an
//! assignment, a loop head or a `var` that would write an `f64` / `i32` variable is rejected,
//! since nothing proves the type of a value taken from an array or an object. The loop-counter
//! proof counts a pattern assignment as a write to every name (`counter::Writes`).

use tsundere_core::Value;
use tsundere_core::build::{intern, number_key};
use tsundere_core::interp::ITER_REGS;
use tsundere_core::opcode::{Op, enc_abc};
use swc_common::{Span, Spanned};
use swc_ecma_ast::*;

use super::expr::unparen;
use super::scope::{Kind, Resolved};
use super::strings::literal_key;
use super::typed::{Ty, ann_ty};
use super::{Compiler, Patch, R};

/// How a pattern's names are written.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    /// The names were just declared (`let`, `const`, a parameter, a `catch` binding): each is
    /// stored and becomes ready.
    Declare,
    /// A `var` declaration: the function's binding of each name (`vars`).
    Var,
    /// An assignment: any assignment target, checked as `=` checks it.
    Assign,
}

/// Code that puts an element's value into the register it is given.
type Emit<'a> = Box<dyn FnOnce(&mut Compiler, usize) -> R<()> + 'a>;

/// Where an element's value comes from.
enum From<'a> {
    /// It is in this register already (a pattern given its whole source).
    Reg(usize),
    Fetch(Emit<'a>),
}

/// The names a binding pattern declares, in order.
pub(super) fn bound_names(p: &Pat, out: &mut Vec<Ident>) {
    match p {
        Pat::Ident(id) => out.push(id.id.clone()),
        Pat::Array(a) => a.elems.iter().flatten().for_each(|e| bound_names(e, out)),
        Pat::Object(o) => {
            for prop in &o.props {
                match prop {
                    ObjectPatProp::KeyValue(kv) => bound_names(&kv.value, out),
                    ObjectPatProp::Assign(a) => out.push(a.key.id.clone()),
                    ObjectPatProp::Rest(r) => bound_names(&r.arg, out),
                }
            }
        }
        Pat::Assign(a) => bound_names(&a.left, out),
        Pat::Rest(r) => bound_names(&r.arg, out),
        Pat::Expr(_) | Pat::Invalid(_) => {}
    }
}

/// The declared type of a pattern, which must be dynamic: an annotation on the whole pattern, or
/// one on a name inside it.
fn typed_ann(p: &Pat) -> Option<Span> {
    let ann = match p {
        Pat::Ident(id) => id.type_ann.as_deref(),
        Pat::Array(a) => a.type_ann.as_deref(),
        Pat::Object(o) => o.type_ann.as_deref(),
        Pat::Rest(r) => r.type_ann.as_deref(),
        _ => None,
    };
    if ann_ty(ann) != Ty::Dyn {
        return Some(p.span());
    }
    match p {
        Pat::Array(a) => a.elems.iter().flatten().find_map(typed_ann),
        Pat::Object(o) => o.props.iter().find_map(|prop| match prop {
            ObjectPatProp::KeyValue(kv) => typed_ann(&kv.value),
            ObjectPatProp::Assign(_) => None,
            ObjectPatProp::Rest(r) => typed_ann(&r.arg),
        }),
        Pat::Assign(a) => typed_ann(&a.left),
        Pat::Rest(r) => typed_ann(&r.arg),
        _ => None,
    }
}

impl Compiler {
    /// Rejects an `f64` / `i32` annotation on a pattern or inside it.
    pub(super) fn untyped_pattern(&self, p: &Pat) -> R<()> {
        match typed_ann(p) {
            Some(span) => Err(self.err(span, "a destructuring pattern cannot be f64 / i32: nothing proves the type of its values")),
            None => Ok(()),
        }
    }

    /// Declares the names of a pattern in the innermost scope, not ready until their value is
    /// stored (`pattern` with `Mode::Declare`).
    pub(super) fn declare_pattern(&mut self, p: &Pat, kind: Kind) -> R<()> {
        self.untyped_pattern(p)?;
        let mut names = Vec::new();
        bound_names(p, &mut names);
        for id in names {
            self.declare(id.sym.as_str(), Ty::Dyn, kind, false, id.span)?;
            // A parameter or a `catch` binding is ready on declaration; one in a pattern is not.
            let l = self.f().scopes.last_mut().unwrap().iter_mut().rev().find(|l| l.name == id.sym.as_str());
            l.unwrap().ready = false;
        }
        Ok(())
    }

    /// `let` / `const` with a pattern: the initialiser into a temporary, then the pattern.
    pub(super) fn init_pattern(&mut self, p: &Pat, init: Option<&Expr>, span: Span) -> R<()> {
        let Some(init) = init else {
            return Err(self.err(span, "a destructuring declaration needs an initialiser"));
        };
        let m = self.mark();
        let src = self.alloc(1, span)?;
        self.expr_to(init, src)?;
        self.pattern(p, src, Mode::Declare)?;
        self.release(m);
        Ok(())
    }

    /// `[a, b] = e` / `({a, b} = e)`: the value of the expression is `e`'s.
    pub(super) fn assign_pattern(&mut self, p: &AssignTargetPat, right: &Expr, dst: Option<usize>) -> R<()> {
        let m = self.mark();
        let src = self.alloc(1, right.span())?;
        self.expr_to(right, src)?;
        match p {
            AssignTargetPat::Array(a) => self.array_pattern(a, src, Mode::Assign)?,
            AssignTargetPat::Object(o) => self.object_pattern(o, src, Mode::Assign)?,
            AssignTargetPat::Invalid(i) => return Err(self.err(i.span, "invalid assignment target")),
        }
        if let Some(d) = dst {
            self.mov(d, src);
        }
        self.release(m);
        Ok(())
    }

    /// Destructures the value in `src`, which nothing else writes while this runs.
    pub(super) fn pattern(&mut self, p: &Pat, src: usize, mode: Mode) -> R<()> {
        match p {
            Pat::Array(a) => self.array_pattern(a, src, mode),
            Pat::Object(o) => self.object_pattern(o, src, mode),
            Pat::Ident(_) | Pat::Expr(_) => self.element(p, None, mode, From::Reg(src)),
            Pat::Assign(a) => self.element(&a.left, Some(&a.right), mode, From::Reg(src)),
            Pat::Rest(r) => Err(self.err(r.span, "a rest element must be last in a pattern")),
            Pat::Invalid(i) => Err(self.err(i.span, "invalid pattern")),
        }
    }

    fn array_pattern(&mut self, a: &ArrayPat, src: usize, mode: Mode) -> R<()> {
        let m = self.mark();
        let it = self.alloc(ITER_REGS, a.span)?;
        self.mov(it, src);
        self.emit(enc_abc(Op::IterInit, it as u32, 0, 0));
        let step = move || {
            From::Fetch(Box::new(move |c: &mut Compiler, v: usize| {
                c.emit(enc_abc(Op::IterStep, v as u32, it as u32, 0));
                Ok(())
            }))
        };
        for (i, el) in a.elems.iter().enumerate() {
            match el {
                // A hole takes a value and drops it.
                None => {
                    let h = self.mark();
                    let t = self.alloc(1, a.span)?;
                    self.emit(enc_abc(Op::IterStep, t as u32, it as u32, 0));
                    self.release(h);
                }
                Some(Pat::Rest(r)) => {
                    if i + 1 != a.elems.len() {
                        return Err(self.err(r.span, "a rest element must be last in a pattern"));
                    }
                    let rest = From::Fetch(Box::new(move |c: &mut Compiler, v: usize| {
                        c.emit(enc_abc(Op::IterRest, v as u32, it as u32, 0));
                        Ok(())
                    }));
                    self.element(&r.arg, None, mode, rest)?;
                }
                Some(Pat::Assign(d)) => self.element(&d.left, Some(&d.right), mode, step())?,
                Some(p) => self.element(p, None, mode, step())?,
            }
        }
        // A pattern that did not take everything leaves its iterator early: it is closed (a
        // rest element ran it to its end). Not when an element throws: a known difference.
        if !matches!(a.elems.last(), Some(Some(Pat::Rest(_)))) {
            self.emit(enc_abc(Op::IterClose, it as u32, 0, 0));
        }
        self.release(m);
        Ok(())
    }

    fn object_pattern(&mut self, o: &ObjectPat, src: usize, mode: Mode) -> R<()> {
        self.emit(enc_abc(Op::ReqObj, src as u32, 0, 0));
        let m = self.mark();
        let rest = matches!(o.props.last(), Some(ObjectPatProp::Rest(_)));
        let nkeys = o.props.len() - rest as usize;
        // With a rest: a copy of the source, then every key, for `ObjRest`.
        let keys = if rest {
            if nkeys > 250 {
                return Err(self.err(o.span, "object pattern with more than 250 properties before its rest"));
            }
            let k = self.alloc(1 + nkeys, o.span)?;
            self.mov(k, src);
            Some(k)
        } else {
            None
        };
        for (i, prop) in o.props.iter().enumerate() {
            let (key, target, default) = match prop {
                ObjectPatProp::KeyValue(kv) => match &*kv.value {
                    Pat::Assign(a) => (&kv.key, &*a.left, Some(&*a.right)),
                    p => (&kv.key, p, None),
                },
                ObjectPatProp::Assign(a) => {
                    let h = self.mark();
                    let key = PropName::Ident(IdentName::new(a.key.sym.clone(), a.key.span));
                    let target = Pat::Ident(a.key.clone());
                    self.key_element(&key, &target, a.value.as_deref(), mode, src, keys.map(|k| k + 1 + i))?;
                    self.release(h);
                    continue;
                }
                ObjectPatProp::Rest(r) => {
                    if i + 1 != o.props.len() {
                        return Err(self.err(r.span, "a rest element must be last in a pattern"));
                    }
                    let k = keys.unwrap();
                    let copy = From::Fetch(Box::new(move |c: &mut Compiler, v: usize| {
                        c.emit(enc_abc(Op::ObjRest, v as u32, k as u32, nkeys as u32));
                        Ok(())
                    }));
                    self.element(&r.arg, None, mode, copy)?;
                    continue;
                }
            };
            let h = self.mark();
            self.key_element(key, target, default, mode, src, keys.map(|k| k + 1 + i))?;
            self.release(h);
        }
        self.release(m);
        Ok(())
    }

    /// One property of an object pattern: the key (a computed one evaluated once, into `slot` when
    /// there is a rest), then the element reading it from `src`.
    fn key_element(&mut self, key: &PropName, target: &Pat, default: Option<&Expr>, mode: Mode, src: usize, slot: Option<usize>) -> R<()> {
        // The key as the read uses it: a name, or a register holding the key value.
        let k: Result<u32, usize> = match key {
            PropName::Ident(id) => {
                if let Some(s) = slot {
                    self.load_str(s, &id.sym.encode_utf16().collect::<Vec<u16>>())?;
                }
                Ok(intern(id.sym.as_str()))
            }
            PropName::Str(st) => {
                if let Some(s) = slot {
                    self.string_lit(st, s)?;
                }
                match literal_key(st) {
                    Ok(atom) => Ok(atom),
                    Err(n) => {
                        let r = self.key_reg(slot, key.span())?;
                        self.load_num(r, n as f64)?;
                        Err(r)
                    }
                }
            }
            PropName::Num(n) => {
                let r = self.key_reg(slot, n.span)?;
                self.load_num(r, n.value)?;
                // An index is an element; any other number names the property of its string.
                if tsundere_core::number::array_index(n.value).is_some() { Err(r) } else { Ok(number_key(n.value)) }
            }
            // Converted at once, before the target is evaluated (KeyedDestructuringAssignmentEvaluation,
            // ECMA-262 13.15.5.6): an object only, a primitive's conversion runs nothing.
            PropName::Computed(c) => {
                let r = self.key_reg(slot, c.span)?;
                self.expr_to(&c.expr, r)?;
                self.emit(enc_abc(Op::ToKey, r as u32, r as u32, 1));
                Err(r)
            }
            // The key of its text: an index is an element, as a number's.
            PropName::BigInt(b) => {
                let text = b.value.to_string();
                match text.parse::<u32>() {
                    Ok(n) if n < u32::MAX => {
                        let r = self.key_reg(slot, b.span)?;
                        self.load_num(r, n as f64)?;
                        Err(r)
                    }
                    _ => {
                        if let Some(s) = slot {
                            self.load_str(s, &text.encode_utf16().collect::<Vec<u16>>())?;
                        }
                        Ok(tsundere_core::build::intern(&text))
                    }
                }
            }
        };
        let read = From::Fetch(Box::new(move |c: &mut Compiler, v: usize| {
            match k {
                Ok(atom) => c.get_prop(v, src, atom),
                Err(r) => {
                    c.emit(enc_abc(Op::GetElem, v as u32, src as u32, r as u32));
                }
            }
            Ok(())
        }));
        self.element(target, default, mode, read)
    }

    /// The register a key value goes in: the rest's slot for it, or a temporary.
    fn key_reg(&mut self, slot: Option<usize>, span: Span) -> R<usize> {
        match slot {
            Some(s) => Ok(s),
            None => self.alloc(1, span),
        }
    }

    /// One element: the target's reference, the value, the default, the store.
    fn element(&mut self, target: &Pat, default: Option<&Expr>, mode: Mode, from: From) -> R<()> {
        let m = self.mark();
        // A member target's object and key come first; a default evaluated later may assign them.
        let member = match (mode, target) {
            (Mode::Assign, Pat::Expr(e)) => match unparen(e) {
                Expr::Member(mem) => Some(self.member_place(mem, default.as_slice())?),
                Expr::SuperProp(sp) => Some(self.super_place(sp)?),
                Expr::Ident(_) => None,
                other => return Err(self.err(other.span(), "invalid assignment target")),
            },
            _ => None,
        };
        // A declared name in a register takes the value directly: it is in its dead zone until
        // stored, so the default cannot read it.
        let direct = match (mode, target) {
            (Mode::Declare, Pat::Ident(id)) => match self.resolve(id.id.sym.as_str()) {
                Some(Resolved::Reg(r)) => Some(r),
                _ => None,
            },
            _ => None,
        };
        let v = match (from, default, direct) {
            // Used where it is: nothing writes it before the store.
            (From::Reg(r), None, None) => r,
            (from, _, _) => {
                let v = match direct {
                    Some(r) => r,
                    None => self.alloc(1, target.span())?,
                };
                match from {
                    From::Reg(r) => self.mov(v, r),
                    From::Fetch(f) => f(self, v)?,
                }
                v
            }
        };
        if let Some(d) = default {
            let skip = self.jump_unless_undefined(v, d.span())?;
            // An anonymous function, arrow or class as the default of a name is named after it.
            let name = match target {
                Pat::Ident(id) => Some(id.id.sym.as_str()),
                Pat::Expr(e) => match unparen(e) {
                    Expr::Ident(id) => Some(id.sym.as_str()),
                    _ => None,
                },
                _ => None,
            };
            match name {
                Some(n) => self.expr_to_named(d, v, n)?,
                None => self.expr_to(d, v)?,
            }
            let here = self.here();
            self.patch(skip, here)?;
        }
        if let Some((obj, key)) = member {
            self.place_set(obj, &key, v)?;
        } else {
            match target {
                Pat::Ident(id) => self.store_name(&id.id, v, mode)?,
                Pat::Expr(e) => match unparen(e) {
                    Expr::Ident(id) => self.store_name(id, v, mode)?,
                    other => return Err(self.err(other.span(), "invalid assignment target")),
                },
                Pat::Array(_) | Pat::Object(_) => self.pattern(target, v, mode)?,
                other => return Err(self.err(other.span(), "invalid destructuring target")),
            }
        }
        self.release(m);
        Ok(())
    }

    /// Stores `v` into the name `id` as `mode` writes it.
    fn store_name(&mut self, id: &Ident, v: usize, mode: Mode) -> R<()> {
        let name = id.sym.as_str();
        match mode {
            Mode::Declare => {
                match self.resolve(name) {
                    Some(Resolved::Reg(r)) => self.mov(r, v),
                    Some(loc) => self.store_var(loc, v)?,
                    None => unreachable!("declared by the caller"),
                }
                self.set_ready(name);
            }
            Mode::Var => {
                self.check_var_target(name, id.span)?;
                let loc = self.resolve(name).unwrap();
                self.store_var(loc, v)?;
            }
            Mode::Assign => {
                self.check_use(name, id.span)?;
                self.check_assign(name, id.span)?;
                if self.var_ty(name) != Ty::Dyn {
                    let ty = self.var_ty(name).name();
                    let msg = format!("`{name}` is {ty}: it cannot be the target of a destructuring pattern or of a loop head (nothing proves the type of the value)");
                    let blame = self.blame_var(name);
                    return Err(self.type_error(id.span, &msg, blame));
                }
                if self.in_tdz(name) {
                    return self.throw_tdz(name, id.span);
                }
                match self.resolve(name) {
                    Some(loc) => self.store_var(loc, v)?,
                    None => return Err(self.err(id.span, &format!("`{name}` is not defined"))),
                }
            }
        }
        Ok(())
    }

    /// A jump taken when `R[r]` is not undefined: the test of a default value.
    pub(super) fn jump_unless_undefined(&mut self, r: usize, span: Span) -> R<Patch> {
        let pos = match self.kidx8v(Value::UNDEFINED) {
            Some(k) => self.emit(enc_abc(Op::JNeK, r as u32, k as u32, 0)),
            None => {
                let m = self.mark();
                let t = self.alloc(1, span)?;
                self.emit(enc_abc(Op::LoadPrim, t as u32, 0, 0));
                let pos = self.emit(enc_abc(Op::JNe, r as u32, t as u32, 0));
                self.release(m);
                pos
            }
        };
        self.emit(0);
        Ok(Patch::Aux(pos))
    }
}
