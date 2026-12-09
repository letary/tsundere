//! The rules of typed fields and dense arrays a strict compile reports at their place.

use super::*;

impl Compiler {
    // -----------------------------------------------------------------------------------------
    // The rules

    /// Whether the rules of what is not a declaration itself are looked for (a dense array's
    /// `delete`, a write past its end): in a module as written, not in a bundler's tree.
    pub(super) fn rules_checked(&self) -> bool {
        self.table.mode != Mode::Lenient
    }

    /// The rules of a class's typed fields (docs/language.md, "Typed fields"): a field declared
    /// `f64` / `i32` (by its annotation or the table's `field_types`) has an initialiser and is not
    /// optional. A strict or checking compile reports each field that breaks one at its place; a
    /// lenient one (a bundler's tree) leaves such a field a hint, as `typed_contracts` does, and
    /// reports nothing. (A bundler's struct class's listed fields have initialisers:
    /// `zero_fields`.)
    pub(in crate::compile) fn typed_field_rules(&mut self, c: &Class) -> R<()> {
        if self.table.mode == Mode::Lenient {
            return Ok(());
        }
        let table = self.table.types().field_types.get(&c.span.lo).cloned().unwrap_or_default();
        for m in &c.body {
            let ClassMember::ClassProp(p) = m else { continue };
            if p.is_static || p.declare || p.is_abstract {
                continue;
            }
            let PropName::Ident(id) = &p.key else { continue };
            let name = id.sym.as_str();
            let kind = match ann_ty(p.type_ann.as_deref()) {
                Ty::Dyn => table.iter().find(|(n, _)| n == name).map_or(Ty::Dyn, |(_, t)| t.ty()),
                t => t,
            };
            let declared = match kind {
                Ty::F64 => "f64",
                Ty::I32 => "i32",
                Ty::Dyn => continue,
            };
            if p.is_optional {
                self.type_note(p.span, &format!("the field `{name}` is declared {declared}: a typed field cannot be optional"), Vec::new())?;
            } else if p.value.is_none() {
                self.type_note(p.span, &format!("the field `{name}` is declared {declared}: a typed field has an initialiser (`{name}: {declared} = 0`)"), Vec::new())?;
            }
        }
        Ok(())
    }

    /// Whether the object literal `o`, the value of `place`, is made in its type's typed layout
    /// (docs/objects.md, "Literal layouts"), and then the kind of each of its keys, in its order
    /// (`names`: the texts of the plain properties it starts with, `objects::object_lit_in`). It is
    /// when every property is plain (a name or a number given once with a value, a shorthand or a
    /// method: no spread, computed key, accessor or `__proto__`), there are at most `MAX_FIELDS` of
    /// them, and each property its type declares `f64` / `i32` (`ObjInfo::kinds`) is a value or a
    /// shorthand among them. No error is reported: a literal without one of them (`{ x } as P`,
    /// which TypeScript lets through; anywhere else its own check reports it) and one that is not
    /// plain (a spread or a computed key may give the property) are ordinary objects, and a
    /// property declared optional (`x?: f64`) is a hint, as a `number` is (`Hint::Number`).
    pub(in crate::compile) fn literal_layout(&mut self, o: &ObjectLit, names: &[String], place: &LiteralPlace) -> R<Option<Vec<Ty>>> {
        if names.len() != o.props.len() {
            return Ok(None);
        }
        let kinds = self.structs.objs[place.obj].kinds.clone();
        let mut made = o.props.len() <= tsundere_core::structs::MAX_FIELDS;
        for (name, _) in &kinds {
            let at = names.iter().position(|n| n == name).map(|i| &o.props[i]);
            match at {
                Some(PropOrSpread::Prop(p)) if matches!(**p, Prop::KeyValue(_) | Prop::Shorthand(_)) => {}
                // A method named like a typed property (no number there), or no such property.
                _ => made = false,
            }
        }
        Ok(made.then(|| names.iter().map(|n| kinds.iter().find(|(m, _)| m == n).map_or(Ty::Dyn, |(_, k)| *k)).collect()))
    }

    /// `delete a[i]` of a variable declared `f64[]` / `i32[]`.
    pub(in crate::compile) fn check_delete(&mut self, target: &Expr) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        if let Expr::Member(m) = unparen(target)
            && let MemberProp::Computed(_) = &m.prop
            && let Expr::Ident(id) = unparen(&m.obj)
            && self.dense_var(id.sym.as_str()).is_some()
        {
            self.type_note(m.span, "an element of a dense array cannot be deleted: it has no holes", Vec::new())?;
        }
        Ok(())
    }

    /// The writes that make a hole in a variable declared `f64[]` / `i32[]` where the module shows
    /// them: `a[a.length + k] = e` with a positive literal `k`, and `a.length = n` past the length
    /// of the literal it was made with (`made`: that length, when the variable is a `const` made
    /// from a literal and nothing else changes its length).
    pub(in crate::compile) fn check_dense_write(&mut self, target: &AssignTarget) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = target else { return Ok(()) };
        let Expr::Ident(id) = unparen(&m.obj) else { return Ok(()) };
        let name = id.sym.as_str();
        if self.dense_var(name).is_none() {
            return Ok(());
        }
        match &m.prop {
            MemberProp::Computed(c) => {
                if let Expr::Bin(b) = unparen(&c.expr)
                    && b.op == BinaryOp::Add
                    && is_length_of(&b.left, name)
                    && const_num(&b.right).is_some_and(|k| k >= 1.0)
                {
                    self.type_note(m.span, "a write past the end of a dense array makes a hole: it has none", Vec::new())?;
                }
            }
            MemberProp::Ident(f) if f.sym == "length" => {
                if self.structs.short_lengths.contains(&m.span.lo) {
                    self.type_note(m.span, "a longer length makes holes in a dense array: it has none", Vec::new())?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The literal of a place declared `f64[]` / `i32[]`: an element that is no number (a string,
    /// a boolean, `null`, an object or array literal) or a hole is an error.
    pub(in crate::compile) fn check_dense_literal(&mut self, e: &Expr) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        let Expr::Array(a) = unparen(e) else { return Ok(()) };
        for el in &a.elems {
            match el {
                None => {
                    self.type_note(a.span, "a dense array's literal has a hole: write a number there", Vec::new())?;
                }
                Some(ExprOrSpread { spread: None, expr }) if !number_like(expr) => {
                    self.type_note(expr.span(), "a dense array's element is a number: this is not one", Vec::new())?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}
