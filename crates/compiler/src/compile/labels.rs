//! Labelled statements and the targets of `break` / `continue`.
//!
//! A target (`JumpTarget`) is on `FnCtx::breaks` (every loop, every `switch`, every labelled
//! statement that is not a loop) and, for a loop, on `continues` too. A label is a name on a
//! target: the labels in front of a loop wait in `FnCtx::labels` until the loop pushes its two
//! targets (`push_loop_targets`), so `continue outer` finds the loop's own continue target; the
//! labels in front of anything else get a break target of their own around it, which a `break`
//! without a label passes over (`plain` is false: only loops and `switch` take those).
//!
//! A jump leaves the tries opened since its target was pushed, running their finalizers first
//! (`leave_tries`). A copy of a `finally` is compiled with the targets cut back to its `try`'s
//! (`hide_above`), so the labels it can see are those around the `try`.

use swc_ecma_ast::*;

use super::{Compiler, JumpTarget, R};

/// Whether `s` is a loop, which a label in front of it names (and `continue` can go to).
fn is_loop(s: &Stmt) -> bool {
    matches!(s, Stmt::For(_) | Stmt::While(_) | Stmt::DoWhile(_) | Stmt::ForOf(_) | Stmt::ForIn(_))
}

impl Compiler {
    /// Pushes the break and continue targets of a loop about to be compiled, named by the labels
    /// waiting in front of it. The loop pops them (`pop_loop_targets`).
    pub(super) fn push_loop_targets(&mut self) {
        let f = self.f();
        let labels = std::mem::take(&mut f.labels);
        let tries = f.tries.len();
        f.breaks.push(JumpTarget { jumps: Vec::new(), tries, labels: labels.clone(), plain: true });
        f.continues.push(JumpTarget { jumps: Vec::new(), tries, labels, plain: true });
    }

    /// Pops a loop's targets: its `continue`s go to `cont`, its `break`s to here.
    pub(super) fn pop_loop_targets(&mut self, cont: usize) -> R<()> {
        let continues = self.f().continues.pop().unwrap();
        self.patch_all(continues.jumps, cont)?;
        let breaks = self.f().breaks.pop().unwrap();
        let end = self.here();
        self.patch_all(breaks.jumps, end)
    }

    /// `l1: l2: s`.
    pub(super) fn labeled(&mut self, l: &LabeledStmt) -> R<()> {
        let mut labels = vec![l.label.sym.to_string()];
        let mut body = &*l.body;
        while let Stmt::Labeled(inner) = body {
            labels.push(inner.label.sym.to_string());
            body = &inner.body;
        }
        for (i, name) in labels.iter().enumerate() {
            let outer = self.f().breaks.iter().any(|t| t.labels.contains(name));
            if outer || labels[..i].contains(name) {
                return Err(self.err(l.span, &format!("label `{name}` is already declared")));
            }
        }
        if is_loop(body) {
            self.f().labels = labels;
            return self.sub_stmt(body);
        }
        let tries = self.f().tries.len();
        self.f().breaks.push(JumpTarget { jumps: Vec::new(), tries, labels, plain: false });
        self.sub_stmt(body)?;
        let target = self.f().breaks.pop().unwrap();
        let end = self.here();
        self.patch_all(target.jumps, end)
    }

    pub(super) fn break_stmt(&mut self, b: &BreakStmt) -> R<()> {
        let found = match &b.label {
            Some(l) => self.f().breaks.iter().rposition(|t| t.labels.iter().any(|n| *n == *l.sym)),
            None => self.f().breaks.iter().rposition(|t| t.plain),
        };
        let Some(at) = found else {
            let msg = match &b.label {
                Some(l) => format!("`break {}`: no such label around it", l.sym),
                None => "`break` outside a loop or a `switch`".to_string(),
            };
            return Err(self.err(b.span, &msg));
        };
        self.jump_to(at, true)
    }

    pub(super) fn continue_stmt(&mut self, c: &ContinueStmt) -> R<()> {
        let found = match &c.label {
            Some(l) => self.f().continues.iter().rposition(|t| t.labels.iter().any(|n| *n == *l.sym)),
            None => self.f().continues.len().checked_sub(1),
        };
        let Some(at) = found else {
            let msg = match &c.label {
                Some(l) => format!("`continue {}`: no loop with that label around it", l.sym),
                None => "`continue` outside a loop".to_string(),
            };
            return Err(self.err(c.span, &msg));
        };
        self.jump_to(at, false)
    }

    /// A jump to target `at` of `breaks` (`brk`) or `continues`, through the finalizers of the
    /// tries it leaves. `leave_tries` puts the stacks back as it found them, so `at` still names
    /// the target after it.
    fn jump_to(&mut self, at: usize, brk: bool) -> R<()> {
        let f = self.f();
        let to = if brk { f.breaks[at].tries } else { f.continues[at].tries };
        let left = self.leave_tries(to)?;
        let j = self.jmp();
        let f = self.f();
        let target = if brk { &mut f.breaks[at] } else { &mut f.continues[at] };
        target.jumps.push(j);
        self.reenter_tries(left);
        Ok(())
    }
}
