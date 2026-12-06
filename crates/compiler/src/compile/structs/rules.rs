//! The rules of struct classes and dense arrays a strict compile reports at their place.

use super::*;

impl Compiler {
    // -----------------------------------------------------------------------------------------
    // The rules

    /// Whether the rules of what is not the class itself are looked for (`delete`, a prototype's
    /// member assigned, a class extended): in a module as written, not in a bundler's tree.
    pub(super) fn rules_checked(&self) -> bool {
        self.table.mode != Mode::Lenient
    }

    /// The struct class `c` (`s`) holds the rules; else each break of them is noted (blaming the
    /// class's entry) and the class is compiled as an ordinary one.
    pub(in crate::compile) fn struct_rules(&mut self, c: &Class, s: usize) -> R<bool> {
        let pos = self.structs.list[s].pos;
        let blame = vec![pos];
        let mut ok = true;
        if let Some(h) = &c.super_class {
            self.type_note(h.span(), "a struct class cannot extend another class", blame.clone())?;
            ok = false;
        }
        let declared: Vec<(String, Option<Ty>)> = self.structs.list[s].fields.clone();
        for (name, kind, span) in written_fields(c) {
            let Some(name) = name else {
                self.type_note(span, "a struct's field has a plain name", blame.clone())?;
                ok = false;
                continue;
            };
            if name == "__proto__" {
                self.type_note(span, "a struct's field cannot be named `__proto__`", blame.clone())?;
                ok = false;
                continue;
            }
            // A bundler's table gives the kinds (the tree has no annotations left).
            let kind = declared.iter().find(|(n, _)| *n == name).and_then(|(_, k)| *k).or((kind != Ty::Dyn).then_some(kind));
            if kind.is_none() {
                self.type_note(span, &format!("the field `{name}` of a struct class is declared f64 or i32"), blame.clone())?;
                ok = false;
            }
        }
        let names: HashSet<&str> = declared.iter().map(|(n, _)| n.as_str()).collect();
        if names.len() != declared.len() {
            self.type_note(c.span, "a struct class declares each field once", blame.clone())?;
            ok = false;
        }
        if declared.len() > tsundere_core::structs::MAX_FIELDS {
            let msg = format!("a struct class has at most {} fields", tsundere_core::structs::MAX_FIELDS);
            self.type_note(c.span, &msg, blame.clone())?;
            ok = false;
        }
        if declared.is_empty() || declared.iter().any(|(_, k)| k.is_none()) {
            ok = false;
        }
        if ok {
            self.structs.compiled += 1;
            // Taken from a bundler's table: an error no entry is blamed for drops it with the rest.
            if self.table.mode == Mode::Lenient {
                self.table.used.insert(pos);
            }
        }
        Ok(ok)
    }

    /// What a declaration says `e` is an instance of (not an inference): what the rules hold the
    /// program to.
    pub(super) fn declared_inst(&self, e: &Expr) -> Option<usize> {
        match unparen(e) {
            Expr::Ident(id) => match self.find(id.sym.as_str()).map(|(l, _)| l.pred) {
                Some(Pred::Inst(s)) => Some(s),
                _ => None,
            },
            e => match self.pred_of(e) {
                Pred::Inst(s) => Some(s),
                _ => None,
            },
        }
    }

    /// `class D extends C` where `C` is a struct class.
    pub(in crate::compile) fn check_extends(&mut self, heritage: &Expr) -> R<()> {
        if self.rules_checked() && matches!(self.pred_of(heritage), Pred::Class(_)) {
            self.type_note(heritage.span(), "a struct class cannot be extended", Vec::new())?;
        }
        Ok(())
    }

    /// `delete p.x` of a field of a predicted struct; `delete a[i]` of a variable declared
    /// `f64[]` / `i32[]`.
    pub(in crate::compile) fn check_delete(&mut self, target: &Expr) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        if let Expr::Member(m) = unparen(target)
            && let MemberProp::Ident(f) = &m.prop
            && let Some(s) = self.declared_inst(&m.obj)
            && self.structs.list[s].fields.iter().any(|(n, k)| n == f.sym.as_str() && k.is_some())
        {
            self.type_note(m.span, "a struct's field cannot be deleted", Vec::new())?;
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

    /// An assignment to `C.prototype.m` (or `C.prototype[k]`) where `C` is a struct class.
    pub(in crate::compile) fn check_proto_write(&mut self, target: &AssignTarget) -> R<()> {
        if !self.rules_checked() {
            return Ok(());
        }
        if let AssignTarget::Simple(SimpleAssignTarget::Member(m)) = target
            && let Expr::Member(p) = unparen(&m.obj)
            && matches!(&p.prop, MemberProp::Ident(id) if id.sym == "prototype")
            && matches!(self.pred_of(&p.obj), Pred::Class(_))
        {
            self.type_note(m.span, "a struct class's prototype is closed: its methods cannot be replaced or added", Vec::new())?;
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
