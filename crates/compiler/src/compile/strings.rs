//! Strings in the source: string literals (constants of the function: one cell per distinct
//! content, owned by the proto), template literals (one `StrCat`), a string literal used as a
//! member key, `typeof`, and regular expression literals (`new RegExp` of two string constants).
//!
//! A key literal is an atom, except one that names an array index: `o["0"]` is `o[0]`, so it
//! compiles to element access and reaches an array's element or a string's unit.

use tsundere_core::build::{self, Units, index_of_units};
use tsundere_core::opcode::{Op, enc_abc};
use swc_ecma_ast::*;

use super::expr::unparen;
use super::scope::Resolved;
use super::{Compiler, Patch, R};

/// The UTF-16 code units of a string literal (lone surrogates kept).
fn units(st: &Str) -> Vec<u16> {
    st.value.to_ill_formed_utf16().collect()
}

/// The atom of a string literal: the same one a string with these units gets at run time.
pub(super) fn str_atom(st: &Str) -> u32 {
    build::intern_units(&units(st))
}

/// A string literal as a member key: `Ok(atom)`, or `Err(index)` when it names an array index.
pub(super) fn literal_key(st: &Str) -> Result<u32, u32> {
    let u = units(st);
    match index_of_units(Units::Wide(&u)) {
        Some(n) => Err(n),
        None => Ok(build::intern_units(&u)),
    }
}

/// Evaluating `e` neither runs code nor reads anything code could change: a literal, a function
/// literal, operators on those. A conversion runs the program's `toString` / `valueOf`, a member
/// read a getter, and either can change what a later read sees: a substitution followed by
/// anything else is converted on the spot.
fn inert(e: &Expr) -> bool {
    match unparen(e) {
        // A regular expression literal is a constructor's call, which can throw.
        Expr::Lit(Lit::Regex(_)) => false,
        Expr::Lit(_) | Expr::Arrow(_) | Expr::Fn(_) => true,
        // `+1n` and an operator on a BigInt and a number throw (as can `1n / 0n`).
        Expr::Unary(u) => u.op != UnaryOp::Delete && inert(&u.arg) && !(u.op == UnaryOp::Plus && has_bigint(&u.arg)),
        Expr::Bin(b) => inert(&b.left) && inert(&b.right) && !has_bigint(&b.left) && !has_bigint(&b.right),
        Expr::Tpl(t) => t.exprs.iter().all(|e| inert(e)),
        _ => false,
    }
}

/// Whether a BigInt literal is among the operands of `e` (an `inert` expression).
fn has_bigint(e: &Expr) -> bool {
    match unparen(e) {
        Expr::Lit(Lit::BigInt(_)) => true,
        Expr::Unary(u) => has_bigint(&u.arg),
        Expr::Bin(b) => has_bigint(&b.left) || has_bigint(&b.right),
        Expr::Tpl(t) => t.exprs.iter().any(|e| has_bigint(e)),
        _ => false,
    }
}

impl Compiler {
    /// `dst` = the string with these units, from the constant table.
    pub(super) fn load_str(&mut self, dst: usize, u: &[u16]) -> R<()> {
        let k = self.kstr(u);
        self.load_k(dst, k)
    }

    /// The index of a string constant.
    pub(super) fn kstr(&mut self, u: &[u16]) -> usize {
        let f = self.f();
        match f.kstr.get(u) {
            Some(&k) => k,
            None => {
                f.k.push(build::string(u));
                f.kstr.insert(u.to_vec(), f.k.len() - 1);
                f.k.len() - 1
            }
        }
    }

    /// The constant index of a string literal `e`, when it fits an 8-bit operand: what `===`
    /// against a literal and a `case` compare with in one instruction (`JEqK`), with no load.
    pub(super) fn str_k8(&mut self, e: &Expr) -> Option<usize> {
        let Expr::Lit(Lit::Str(st)) = unparen(e) else { return None };
        let u = units(st);
        let f = self.f();
        (f.kstr.contains_key(&u) || f.k.len() < 256).then(|| self.kstr(&u)).filter(|k| *k < 256)
    }

    pub(super) fn string_lit(&mut self, st: &Str, dst: usize) -> R<()> {
        self.load_str(dst, &units(st))
    }

    /// A template literal: its strings and substitutions in consecutive registers, then one
    /// `StrCat`. JS converts each substitution to a string before it evaluates the next one, so
    /// a substitution is converted on the spot (`ToStr`) unless every later one is `inert`.
    pub(super) fn template(&mut self, t: &Tpl, dst: usize) -> R<()> {
        let mut texts = Vec::new();
        for q in &t.quasis {
            match &q.cooked {
                Some(c) => texts.push(c.to_ill_formed_utf16().collect::<Vec<u16>>()),
                None => return Err(self.err(q.span, "invalid escape in a template literal")),
            }
        }
        if t.exprs.is_empty() {
            self.load_str(dst, &texts[0])?;
            return Ok(());
        }
        let n = texts.iter().filter(|u| !u.is_empty()).count() + t.exprs.len();
        if n > 250 {
            return Err(self.err(t.span, "template literal with more than 250 parts"));
        }
        let m = self.mark();
        let first = self.alloc(n, t.span)?;
        let mut r = first;
        for (i, text) in texts.iter().enumerate() {
            if !text.is_empty() {
                self.load_str(r, text)?;
                r += 1;
            }
            if let Some(e) = t.exprs.get(i) {
                self.expr_to(e, r)?;
                if !t.exprs[i + 1..].iter().all(|later| inert(later)) {
                    self.emit(enc_abc(Op::ToStr, r as u32, r as u32, 0));
                }
                r += 1;
            }
        }
        self.emit(enc_abc(Op::StrCat, dst as u32, first as u32, n as u32));
        self.release(m);
        Ok(())
    }

    /// A tagged template, `` tag`a${x}b` ``: a call of the tag with the template's strings (an
    /// array of the cooked texts with the raw ones as its `raw`) and then the values.
    ///
    /// JS makes the strings array once per place in the source: every evaluation hands the tag
    /// the same object, which programs use as a cache key. It lives in a module slot of the
    /// site's own, made the first time the site runs. JS also freezes the two arrays; this
    /// engine cannot freeze an array yet, so they are not (a known difference). A text with an
    /// escape that is not one (`\u` alone) is undefined in the cooked array.
    pub(super) fn tagged(&mut self, t: &TaggedTpl, dst: usize) -> R<()> {
        let tpl = &*t.tpl;
        let n = tpl.exprs.len();
        if 2 * tpl.quasis.len() + n > 240 {
            return Err(self.err(t.span, "a tagged template with more than 120 parts is not supported"));
        }
        let m = self.mark();
        let w = self.window(1 + n, Some(dst), t.span)?;
        let method = match unparen(&t.tag) {
            Expr::Member(mem) => {
                self.expr_to(&mem.obj, w + 3)?;
                self.get_member(w, w + 3, &mem.prop)?;
                true
            }
            other => {
                self.expr_to(other, w)?;
                false
            }
        };
        // The strings: the site's slot, filled when it is still empty.
        let site = Resolved::Slot(self.slots.len());
        self.slots.push(format!("<template {}>", self.slots.len()));
        self.load_var(w + 4, site)?;
        let made = self.emit(enc_abc(Op::JmpNotNil, (w + 4) as u32, 0, 0));
        self.emit(0);
        let h = self.mark();
        let count = tpl.quasis.len();
        let first = self.alloc(2 * count + 1, t.span)?;
        for (i, q) in tpl.quasis.iter().enumerate() {
            match &q.cooked {
                Some(c) => self.load_str(first + i, &c.to_ill_formed_utf16().collect::<Vec<u16>>())?,
                None => {
                    self.emit(enc_abc(Op::LoadPrim, (first + i) as u32, 0, 0));
                }
            }
            self.load_str(first + count + i, &q.raw.encode_utf16().collect::<Vec<u16>>())?;
        }
        let raw = first + 2 * count;
        self.emit(enc_abc(Op::NewArr, raw as u32, (first + count) as u32, count as u32));
        self.emit(enc_abc(Op::NewArr, (w + 4) as u32, first as u32, count as u32));
        self.set_prop(w + 4, tsundere_core::build::intern("raw"), raw);
        self.store_var(site, w + 4)?;
        self.release(h);
        let here = self.here();
        self.patch(Patch::Aux(made), here)?;
        for (i, e) in tpl.exprs.iter().enumerate() {
            self.expr_to(e, w + 5 + i)?;
        }
        self.emit(enc_abc(if method { Op::CallM } else { Op::Call }, w as u32, (1 + n) as u32, 0));
        self.mov(dst, w);
        self.release(m);
        Ok(())
    }

    /// `typeof x`. A name declared nowhere is looked up on the global object, where a name it
    /// does not have is "undefined", not an error.
    pub(super) fn type_of(&mut self, arg: &Expr, dst: usize) -> R<()> {
        let m = self.mark();
        let r = self.typeof_operand(arg)?;
        self.emit(enc_abc(Op::TypeOf, dst as u32, r as u32, 0));
        self.release(m);
        Ok(())
    }

    /// The register holding the operand of `typeof` (the caller owns the mark): a name declared
    /// nowhere is the global object's property, undefined when it has none (`GetGlobal` with
    /// C = 1), not an error.
    pub(super) fn typeof_operand(&mut self, arg: &Expr) -> R<usize> {
        if let Expr::Ident(id) = unparen(arg)
            && id.sym != "arguments"
            && self.find(id.sym.as_str()).is_none()
        {
            let t = self.alloc(1, id.span)?;
            self.emit(enc_abc(Op::GetGlobal, t as u32, 0, 1));
            self.emit(build::intern(id.sym.as_str()));
            return Ok(t);
        }
        self.expr_any(arg)
    }

    /// A regular expression literal `/pattern/flags`: `new RegExp("pattern", "flags")` with the
    /// realm's constructor (the global's slot, whatever shadows the name), a new object each time
    /// it is evaluated, as JS has it. The pattern is the literal's source text, which is what the
    /// constructor parses. A literal the matcher rejects is an early error in JS, so it is
    /// checked here with the parser of the matcher the constructor uses (`tsundere-regexp`): a
    /// pattern or flags that are wrong fail the compilation, not the first evaluation.
    pub(super) fn regex_lit(&mut self, re: &Regex, dst: usize) -> R<()> {
        let Some(slot) = self.slots.iter().position(|n| n == "RegExp") else {
            return Err(self.err(re.span, "the realm has no `RegExp` to make a regular expression literal with"));
        };
        let known = "dgimsuvy";
        let flags = re.flags.as_str();
        if flags.chars().any(|c| !known.contains(c) || flags.matches(c).count() > 1) || (flags.contains('u') && flags.contains('v')) {
            return Err(self.err(re.span, &format!("Invalid regular expression flags: /{}/{flags}", re.exp)));
        }
        let pattern: Vec<u16> = re.exp.encode_utf16().collect();
        // What the matcher takes of the flags: `d`, `g` and `y` are the builtin's own.
        let matcher: String = flags.chars().filter(|c| "imsuv".contains(*c)).collect();
        let syntax = tsundere_regexp::Flags::parse(&matcher).expect("the flags were checked");
        if let Err(e) = tsundere_regexp::validate(&pattern, syntax) {
            return Err(self.err(re.span, &format!("Invalid regular expression: /{}/{flags}: {e}", re.exp)));
        }
        let flags: Vec<u16> = re.flags.encode_utf16().collect();
        let m = self.mark();
        let save = self.new_save(dst, re.span)?;
        let w = self.window(2, None, re.span)?;
        self.load_var(w, super::scope::Resolved::Slot(slot))?;
        self.mov(w + 3, w);
        self.load_str(w + 4, &pattern)?;
        self.load_str(w + 5, &flags)?;
        self.construct(w, 2, save);
        self.mov(dst, save);
        self.release(m);
        Ok(())
    }
}
