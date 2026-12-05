//! The forms of the language rejected before anything is compiled, with a message that names
//! them, wherever they are in the module: `with` (sloppy-mode only, and every program is strict).
//! Each is a compile error, never a different result. What the compiler meets later and cannot
//! compile is refused where it meets it (decorators in `class`, parameter properties, a
//! `namespace` in `stmt`, `import` / `export` in `Compiler::module`); a TypeScript `enum` is
//! lowered before this runs (`enums`).

use swc_common::Span;
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};

/// The first unsupported form in the module: where it is and what it is.
#[derive(Default)]
pub(super) struct Unsupported {
    pub(super) first: Option<(Span, &'static str)>,
}

impl Unsupported {
    pub(super) fn of(m: &Module) -> Option<(Span, &'static str)> {
        let mut u = Unsupported::default();
        m.visit_with(&mut u);
        u.first
    }

    fn found(&mut self, span: Span, what: &'static str) {
        self.first.get_or_insert((span, what));
    }
}

impl Visit for Unsupported {
    fn visit_with_stmt(&mut self, n: &WithStmt) {
        self.found(n.span, "`with` is not supported");
    }
}
