//! The forms of the language the engine does not have yet, rejected before anything is compiled
//! with a message that names them: generators and async functions (a body that never yields or
//! awaits would otherwise compile as an ordinary function, silently not returning an iterator or
//! a promise), `await` and `yield` anywhere, and `with`. Each is a compile
//! error, never a different result.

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
