//! Inlined calls: a small method's or getter's body put where it is called, behind a guard that
//! proves at run time that the call or the read as written would run exactly that function
//! (docs/language.md, "Inlined calls"; the guards: `tsundere_core`'s `interp/guards.rs`).
//!
//! **Which sites.** A bundler names the function a call `x.m(...)` or a read `x.p` reaches
//! (`TypeTable::targets`, by where the member's name starts); `TSUN_INLINE_OWN=1` makes the
//! compiler name them itself where exactly one class of the module declares a member of that name,
//! `TSUN_INLINE_OWN=2` the first class's whatever the others declare (a measuring aid and test
//! scaffolding, off by default: `own_targets`). A name is a hint: a wrong one costs the guard,
//! which then always misses.
//!
//! **Which functions** (`Callee`, `plain`, `Template::check`): a method or a getter of a class the
//! module declares at its top level (`class A {}`, `var A = class {}`), static or not; not a
//! generator or an async function; its parameters plain names (no default, pattern or rest);
//! its body with no function, arrow, class, `super`, `new.target`, private name, `arguments`,
//! `eval`, `try`, the class's own name (an inner binding, which the module can shadow by
//! assigning the outer one), at most `MAX_BODY` instructions compiled (`TSUN_INLINE_MAX`), with
//! no captured variable and no handler. So every name it reads that it does not declare is a
//! binding of the module (a slot) or a global, which the caller reaches the same way.
//!
//! **How.** The body is compiled exactly as the method is (`body_template`: its context replicated,
//! the class's prediction of `this`, the module's statement the class is made at, its declared
//! types and gates), but as a template, which becomes no function: its registers are the frame the
//! call would have built (r0 `this`, then the parameters, then its locals), its code is put in the
//! caller with every register moved by the frame's place (`relocate`): a method's frame at the
//! call's window, where `this` and the arguments already are (`this` at R[A + 3]); a getter's at
//! its receiver when that is the top temporary, else above the caller's registers, with `this` the
//! receiver's own register where the body only reads it (`Template::reads_this`), else the
//! receiver copied in. A return is a move into the call's result (none when the instruction before
//! it can write the result itself) and a jump past the site (none at the body's end). The guard
//! jumps to the body when it holds; the call or the read as written comes first and jumps over it,
//! so the path a guard proves has no jump of its own:
//!
//! ```text
//! GetProp   rM, rX, m          (the call's own read, unchanged)
//! <arguments>
//! GuardFn   rM, F -> body      GuardGetter rX, p, F -> body
//! CallM     ...                GetProp rD, rX, p
//! Jmp       end                Jmp     end
//! body: <the missing arguments undefined; the body, a return into rM / rD>
//! end:
//! ```
//!
//! What differs from the call: no frame, so a stack overflow's RangeError comes deeper and an
//! error thrown in the body lists no frame of its own (the caller's frame names the call's
//! statement); the body's dead registers keep what they hold until the caller overwrites them or
//! returns (a weak reference's target can live that much longer). Nested bodies are inlined up to
//! `MAX_DEPTH` deep, a function into itself never, and one function grows by at most `MAX_GROWTH`
//! words.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use swc_common::{BytePos, Span};
use swc_ecma_ast::*;
use swc_ecma_visit::{Visit, VisitWith};
use tsundere_core::opcode::{self, Aux, Field, Layout, Op, enc_abc, enc_j};
use tsundere_core::{Proto, Value};

use super::class::FnClass;
use super::expr::unparen;
use super::objects::Pending;
use super::structs::Pred;
use super::table::{Mode, Target, TargetKind};
use super::{Body, Compiler, Depth, FnKind, Patch, R};

/// The most instructions an inlined body is compiled to (`TSUN_INLINE_MAX=n` sets it). A method
/// of four statements on its object's typed fields is 36 with its guards' misses, one that
/// steers a body by two square roots 55: at 40 the first fit and little else did. bench/typed's
/// programs at 40, 80, 120 and 200, compiled: aspects.ts 150.7, 66.7, 66.4, 66.5 ms; the others
/// the same within 3 % (raysphere.ts 43.0 at each).
const MAX_BODY: usize = 80;
/// How deep inlined bodies nest: a caller, a body inlined into it, one inlined into that.
const MAX_DEPTH: usize = 2;
/// The most words the bodies inlined into one function add to it.
const MAX_GROWTH: usize = 1024;
/// The most registers an inlined body's frame has.
const MAX_FRAME: usize = 48;
/// The registers past which nothing is inlined (a function has 250).
const REG_LIMIT: usize = 240;

/// `TSUN_INLINE_MAX`, else `MAX_BODY`. Read once.
fn max_body() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("TSUN_INLINE_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(MAX_BODY))
}

/// How the compiler names the targets itself (`TSUN_INLINE_OWN`, test scaffolding and a measuring
/// aid; `own_targets`). Read once.
#[derive(Clone, Copy, PartialEq)]
enum Own {
    Off,
    /// `TSUN_INLINE_OWN=1`: a name exactly one class declares a member of.
    Unique,
    /// `TSUN_INLINE_OWN=2`: the first method or getter of the name any class declares, whatever
    /// the others: most sites that meet another class's member then miss (a stress of the guards).
    First,
}

fn own_mode() -> Own {
    static MODE: std::sync::OnceLock<Own> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("TSUN_INLINE_OWN").as_deref() {
        Ok("1") => Own::Unique,
        Ok("2") => Own::First,
        _ => Own::Off,
    })
}

/// A method or getter that may be inlined (see the module comment), by where its function starts.
pub(super) struct Callee {
    func: Function,
    kind: TargetKind,
    is_static: bool,
    /// Its class's node, whose prediction `this` gets.
    class: BytePos,
    /// The module's statement that makes the class (`structs::Structs::top`).
    stmt: usize,
    /// Its function's name (`get x` for a getter).
    name: String,
}

/// A constant of a template, by what the caller's table finds it by.
enum Konst {
    /// A number or a primitive: its bits.
    Bits(Value),
    Str(Vec<u16>),
    BigInt(String),
}

/// A body compiled to be inlined (`body_template`): the method's code as its own function would have
/// it, for a frame of `nregs` registers that starts with `this` and its `nparams` parameters.
pub(super) struct Template {
    code: Vec<u32>,
    consts: Vec<Konst>,
    arrays: Vec<Box<[Value]>>,
    nregs: usize,
    nparams: usize,
    /// Its `NewStruct`s whose constructor is not compiled yet (`fresh`), and its own guards' functions.
    struct_fixups: Vec<(usize, BytePos)>,
    inline_fixups: Vec<(usize, BytePos)>,
    /// The functions inlined into it, at any depth.
    inlined: Vec<BytePos>,
    /// Its code only reads r0 (`this`), one register at a time (`only_reads_this`): a caller's
    /// register can be its `this`.
    reads_this: bool,
    /// Its instructions' declared kinds (`FnCtx::hints`).
    hints: Vec<(usize, u8)>,
}

/// A template's code moved to a frame of the caller (`relocate`): its words, where its returns'
/// jumps are (to the end of the site), and its fixups at their new places.
struct Moved {
    words: Vec<u32>,
    exits: Vec<usize>,
    struct_fixups: Vec<(usize, BytePos)>,
    inline_fixups: Vec<(usize, BytePos)>,
    hints: Vec<(usize, u8)>,
}

/// What a compile knows of inlining (`Compiler::inline`).
#[derive(Default)]
pub(super) struct Inline {
    /// The sites' targets this compile takes: a candidate's (`callees`), of its kind.
    targets: HashMap<BytePos, Target>,
    callees: HashMap<BytePos, Rc<Callee>>,
    /// The templates made, by function and depth (`None`: it cannot be inlined).
    templates: HashMap<(BytePos, usize), Option<Rc<Template>>>,
    /// How many templates are being compiled, one in the other.
    depth: usize,
    /// The functions whose code is being compiled, a template's or a function's (`no_recursion`).
    stack: Vec<BytePos>,
    /// The proto each candidate was compiled to (the first, if a copy of a `finally` compiled it
    /// again): what its guards name.
    pub(super) protos: HashMap<BytePos, usize>,
    /// The guards of finished functions, whose function word `fix_inline_guards` sets: the
    /// function, the guard's place, the callee.
    pub(super) fixups: Vec<(usize, usize, BytePos)>,
}

/// The opcodes no inlined body may have: what reads or makes the frame's own (its closure, its
/// captured variables, a constructor's or a generator's state), what makes a function.
fn denied(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Halt | GetterEnd
            | SetterEnd
            | Closure
            | NewCell
            | GetUp
            | SetUp
            | LoadCallee
            | NewTarget
            | CheckThis
            | DerivedRet
            | GetSuper
            | SuperBase
            | GetRecv
            | SetRecv
            | Class
            | InitFields
            | NewPriv
            | DefPriv
            | GetPriv
            | SetPriv
            | CheckPriv
            | HasPriv
            | GenStart
            | AsyncStart
            | Yield
            | Resume
            | ResumeRaw
            | Delegate
            | AsyncDelegate
            | AsyncDelegateStep
            | AsyncIterInit
            | AsyncIterNext
            | AsyncIterStep
            | AsyncIterClose
            | IterCheck
    )
}

/// The opcodes that write their A last and read nothing of it, with no jump: `R[A] = f(...)`. The
/// one before a return that reads its A can write the call's result itself (`relocate`).
fn writes_a(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Move | LoadK
            | LoadI
            | LoadPrim
            | GetMod
            | Add
            | Sub
            | Mul
            | Div
            | Mod
            | AddK
            | SubK
            | MulK
            | DivK
            | ModK
            | AddI
            | SubI
            | Pow
            | BitAnd
            | BitOr
            | BitXor
            | Shl
            | Shr
            | UShr
            | Neg
            | BitNot
            | AddF
            | AddKF
            | SubF
            | SubKF
            | MulF
            | MulKF
            | DivF
            | DivKF
            | ModF
            | ModKF
            | DivW
            | BitAndW
            | BitOrW
            | BitXorW
            | ShlW
            | ShrW
            | UShrW
            | WToF
            | ToF64
            | ToI32
            | AddWrap
            | SubWrap
            | MulWrap
            | TypeOf
            | ToStr
            | ToNum
            | ToNumeric
            | Incr
            | GetProp
            | GetElem
            | GetElemI
            | GetFieldNF
            | GetFieldNW
            | GetElemFN
            | GetElemFNI
            | GetPropN
            | GetFieldD
            | GetNumF
            | GetNumFI
            | GetNumW
            | GetNumWI
            | InstanceOf
            | In
            | GetGlobal
            | NewArrK
    )
}

/// Whether a body reads only what its caller reaches the same way (see the module comment), and
/// how many expressions and statements it has.
struct Plain<'a> {
    /// The class's own name, bound inside it.
    inner: Option<&'a str>,
    ok: bool,
    nodes: usize,
}

impl Visit for Plain<'_> {
    fn visit_function(&mut self, _: &Function) {
        self.ok = false;
    }
    fn visit_arrow_expr(&mut self, _: &ArrowExpr) {
        self.ok = false;
    }
    fn visit_class(&mut self, _: &Class) {
        self.ok = false;
    }
    fn visit_getter_prop(&mut self, _: &GetterProp) {
        self.ok = false;
    }
    fn visit_setter_prop(&mut self, _: &SetterProp) {
        self.ok = false;
    }
    fn visit_super(&mut self, _: &Super) {
        self.ok = false;
    }
    fn visit_meta_prop_expr(&mut self, _: &MetaPropExpr) {
        self.ok = false;
    }
    fn visit_private_name(&mut self, _: &PrivateName) {
        self.ok = false;
    }
    fn visit_try_stmt(&mut self, _: &TryStmt) {
        self.ok = false;
    }
    fn visit_yield_expr(&mut self, _: &YieldExpr) {
        self.ok = false;
    }
    fn visit_await_expr(&mut self, _: &AwaitExpr) {
        self.ok = false;
    }
    fn visit_with_stmt(&mut self, _: &WithStmt) {
        self.ok = false;
    }
    fn visit_ident(&mut self, id: &Ident) {
        let n = id.sym.as_str();
        if n == "arguments" || n == "eval" || Some(n) == self.inner {
            self.ok = false;
        }
    }
    fn visit_expr(&mut self, e: &Expr) {
        self.nodes += 1;
        e.visit_children_with(self);
    }
    fn visit_stmt(&mut self, s: &Stmt) {
        self.nodes += 1;
        s.visit_children_with(self);
    }
}

/// Whether the function `f` of a class whose own name is `inner` may be inlined, as far as its
/// tree says (`Template::check` says the rest).
fn plain(f: &Function, inner: Option<&str>) -> bool {
    let Some(body) = &f.body else { return false };
    if f.is_generator || f.is_async || !f.decorators.is_empty() {
        return false;
    }
    let simple = |p: &Param| p.decorators.is_empty() && matches!(&p.pat, Pat::Ident(id) if id.id.sym != "this" && Some(id.id.sym.as_str()) != inner);
    if !f.params.iter().all(simple) {
        return false;
    }
    let mut v = Plain { inner, ok: true, nodes: 0 };
    body.stmts.visit_with(&mut v);
    v.ok && v.nodes <= 8 * max_body()
}

/// The static name of a class member's key.
fn key_name(k: &PropName) -> Option<String> {
    match k {
        PropName::Ident(id) => Some(id.sym.to_string()),
        PropName::Str(s) => s.value.as_str().map(String::from),
        _ => None,
    }
}

/// The targets `TSUN_INLINE_OWN=1` names: for each name that exactly one class of the module (at
/// any depth) declares a member of, and that class one method or one getter of (a setter beside
/// a getter allowed; nothing else of the name), every call `x.name(...)` of a method's, every read
/// `x.name` of a getter's. With `TSUN_INLINE_OWN=2` (`first`), the first method or getter of the
/// name in the module, whatever else declares it. A guess, which the guard holds to the truth.
fn own_targets(stmts: &[Stmt], first: bool) -> HashMap<BytePos, Target> {
    #[derive(Default)]
    struct Named {
        classes: HashSet<BytePos>,
        methods: Vec<BytePos>,
        getters: Vec<BytePos>,
        /// Fields of the name: a field is an own property, which no prototype's member is.
        fields: usize,
    }
    #[derive(Default)]
    struct Members(HashMap<String, Named>);
    impl Visit for Members {
        fn visit_class(&mut self, c: &Class) {
            for m in &c.body {
                let (key, what) = match m {
                    ClassMember::Method(cm) => (&cm.key, Some((cm.kind, cm.function.span.lo))),
                    ClassMember::ClassProp(p) => (&p.key, None),
                    _ => continue,
                };
                let Some(name) = key_name(key) else { continue };
                let e = self.0.entry(name).or_default();
                e.classes.insert(c.span.lo);
                match what {
                    Some((MethodKind::Method, lo)) => e.methods.push(lo),
                    Some((MethodKind::Getter, lo)) => e.getters.push(lo),
                    Some((MethodKind::Setter, _)) => {}
                    None => e.fields += 1,
                }
            }
            c.visit_children_with(self);
        }
    }
    let mut members = Members::default();
    stmts.visit_with(&mut members);
    let mut unique: HashMap<String, Target> = HashMap::new();
    for (name, e) in members.0 {
        if first {
            let m = e.methods.iter().map(|f| (*f, TargetKind::Method));
            let g = e.getters.iter().map(|f| (*f, TargetKind::Getter));
            if let Some((func, kind)) = m.chain(g).min_by_key(|(f, _)| *f) {
                unique.insert(name, Target { func, kind });
            }
            continue;
        }
        if e.classes.len() != 1 || e.fields != 0 {
            continue;
        }
        match (&e.methods[..], &e.getters[..]) {
            ([m], []) => _ = unique.insert(name, Target { func: *m, kind: TargetKind::Method }),
            ([], [g]) => _ = unique.insert(name, Target { func: *g, kind: TargetKind::Getter }),
            _ => {}
        }
    }
    struct Sites<'a> {
        unique: &'a HashMap<String, Target>,
        out: HashMap<BytePos, Target>,
    }
    impl Visit for Sites<'_> {
        fn visit_call_expr(&mut self, c: &CallExpr) {
            if let swc_ecma_ast::Callee::Expr(e) = &c.callee
                && let Expr::Member(m) = unparen(e)
                && let MemberProp::Ident(id) = &m.prop
                && let Some(t) = self.unique.get(id.sym.as_str()).filter(|t| t.kind == TargetKind::Method)
            {
                self.out.insert(id.span.lo, *t);
                m.obj.visit_with(self);
                c.args.visit_with(self);
                return;
            }
            c.visit_children_with(self);
        }
        fn visit_member_expr(&mut self, m: &MemberExpr) {
            if let MemberProp::Ident(id) = &m.prop
                && let Some(t) = self.unique.get(id.sym.as_str()).filter(|t| t.kind == TargetKind::Getter)
            {
                self.out.insert(id.span.lo, *t);
            }
            m.visit_children_with(self);
        }
    }
    let mut sites = Sites { unique: &unique, out: HashMap::new() };
    stmts.visit_with(&mut sites);
    sites.out
}

impl Compiler {
    /// The candidates of the module's top level and the sites' targets this compile takes, before
    /// its statements are compiled (`module`).
    pub(super) fn prepare_inline(&mut self, stmts: &[Stmt]) {
        // A check builds nothing.
        if self.table.mode == Mode::Checking {
            return;
        }
        let mut targets = self.table.types().targets.clone();
        if own_mode() != Own::Off {
            for (k, t) in own_targets(stmts, own_mode() == Own::First) {
                targets.entry(k).or_insert(t);
            }
        }
        if targets.is_empty() {
            return;
        }
        let mut callees = HashMap::new();
        for (i, s) in stmts.iter().enumerate() {
            match s {
                Stmt::Decl(Decl::Class(c)) if !c.declare => candidates(&c.class, Some(c.ident.sym.as_str()), i, &mut callees),
                Stmt::Decl(Decl::Var(v)) if !v.declare => {
                    for d in &v.decls {
                        if let Some(init) = &d.init
                            && let Expr::Class(ce) = unparen(init)
                        {
                            candidates(&ce.class, ce.ident.as_ref().map(|i| i.sym.as_str()), i, &mut callees);
                        }
                    }
                }
                _ => {}
            }
        }
        targets.retain(|_, t| callees.get(&t.func).is_some_and(|c: &Rc<Callee>| c.kind == t.kind));
        self.inline.targets = targets;
        self.inline.callees = callees;
    }

    /// The template of the method a call `x.name(...)` of `n` arguments reaches, when it is to be
    /// inlined: the target's, with its function.
    pub(super) fn method_inline(&mut self, callee: &Expr, n: usize) -> Option<(Rc<Template>, BytePos)> {
        let Expr::Member(m) = unparen(callee) else { return None };
        let MemberProp::Ident(id) = &m.prop else { return None };
        let (t, f) = self.site_template(id.span.lo, TargetKind::Method)?;
        (n <= t.nparams).then_some((t, f))
    }

    /// The template of the getter a read `x.name` reaches, when it is to be inlined.
    pub(super) fn getter_inline(&mut self, name: &IdentName) -> Option<(Rc<Template>, BytePos)> {
        self.site_template(name.span.lo, TargetKind::Getter)
    }

    /// The template of the site whose member's name starts at `at`, of `kind`, when one is to be
    /// inlined there: not in a region's typed code (whose misses must have done nothing), not past
    /// the depth, the growth or into itself.
    fn site_template(&mut self, at: BytePos, kind: TargetKind) -> Option<(Rc<Template>, BytePos)> {
        if self.inline.targets.is_empty() || at.is_dummy() {
            return None;
        }
        let t = *self.inline.targets.get(&at)?;
        if t.kind != kind || self.spec.is_some() || self.inline.depth >= MAX_DEPTH || self.f().inlined_words >= MAX_GROWTH || self.on_stack(t.func) {
            return None;
        }
        Some((self.body_template(t.func)?, t.func))
    }

    /// Whether the function at `f` is being compiled: a body never goes into itself.
    fn on_stack(&self, f: BytePos) -> bool {
        self.inline.stack.contains(&f) || self.fns.iter().any(|c| c.span.lo == f && !matches!(c.kind, FnKind::Main))
    }

    /// The template of the candidate at `f` for this depth (made once, and again where one it
    /// inlined is being compiled), or `None`.
    fn body_template(&mut self, f: BytePos) -> Option<Rc<Template>> {
        let depth = self.inline.depth + 1;
        match self.inline.templates.get(&(f, depth)) {
            Some(None) => return None,
            Some(Some(t)) if !t.inlined.iter().any(|c| self.on_stack(*c)) => return Some(t.clone()),
            _ => {}
        }
        let callee = self.inline.callees.get(&f)?.clone();
        let t = self.compile_template(&callee, depth).map(Rc::new);
        self.inline.templates.insert((f, depth), t.clone());
        t
    }

    /// Compiles the body of `callee` as its method is compiled, in the context its class gives
    /// it (the module's scope, the class's statement, its prediction of `this`), and nothing of the
    /// caller's: a template, or `None` when it cannot be inlined.
    fn compile_template(&mut self, callee: &Callee, depth: usize) -> Option<Template> {
        // Out of sight: the functions being compiled (the caller), the module's scopes inside
        // its top level, the state an expression's compile keeps.
        let tail = self.fns.split_off(1);
        let stack = self.inline.stack.len();
        self.inline.stack.extend(tail.iter().filter(|f| !matches!(f.kind, FnKind::Main)).map(|f| f.span.lo));
        let main = &self.fns[0];
        let depth_of_main = Depth { scopes: 1.min(main.scopes.len()), breaks: main.breaks.len(), continues: main.continues.len() };
        let hidden = self.fns[0].hide_above(depth_of_main);
        let pending = self.pending.take();
        let flags = (self.next_generator, self.next_async, self.next_gated, self.arguments_length.take());
        let spec = self.spec.take();
        let views = (self.no_spec, self.index_arith, self.conv_view);
        (self.no_spec, self.index_arith, self.conv_view) = (false, false, false);
        let top = self.structs.top;
        self.structs.top = Some((callee.stmt, false));
        let walk = self.walk.take();
        let outer = self.inline.depth;
        self.inline.depth = depth;
        let protos = self.protos.len();

        let t = self.template_body(callee);

        self.inline.depth = outer;
        self.walk = walk;
        self.structs.top = top;
        (self.no_spec, self.index_arith, self.conv_view) = views;
        self.spec = spec;
        (self.next_generator, self.next_async, self.next_gated, self.arguments_length) = flags;
        self.pending = pending;
        self.fns.truncate(1);
        self.fns[0].unhide(hidden);
        self.fns.extend(tail);
        self.inline.stack.truncate(stack);
        // A function made inside it (none passes `plain`) would be a proto of its own.
        let t = t.ok().flatten()?;
        (self.protos.len() == protos).then_some(t)
    }

    /// `compile_template`'s compile, in the context it set.
    fn template_body(&mut self, callee: &Callee) -> R<Option<Template>> {
        let f = &callee.func;
        let Some(body) = &f.body else { return Ok(None) };
        let params: Vec<Pat> = f.params.iter().map(|p| p.pat.clone()).collect();
        let sig = self.sig_of(&params, f.return_type.as_deref(), f.span.lo);
        let sig = self.gated(sig, false, f.span)?;
        let this_pred = if callee.is_static { Pred::None } else { self.structs.class_obj.get(&callee.class).map_or(Pred::None, |i| Pred::Obj(*i)) };
        let home = if callee.is_static { "%shome" } else { "%home" };
        self.pending = Some(Pending { class: FnClass { home: Some(home.into()), this_pred, ..FnClass::default() } });
        self.next_generator = false;
        self.next_async = false;
        self.open_function(&callee.name, FnKind::Method, &params, Body::Block(&body.stmts), f.span, sig.as_ref())?;
        // What `finish_fn` does before it makes a proto: the converting reads' stubs, the return
        // at the end.
        self.flush_stubs(0, f.span.lo)?;
        let reachable = {
            let c = self.f();
            super::stmt::end_reachable(&c.code, &c.handlers)
        };
        if reachable {
            self.ret_undef(f.span)?;
        }
        let c = self.fns.pop().expect("the template's function");
        // Its constants by what the caller finds them by; its own cells released (a proto of no
        // code takes them over and drops them).
        let mut consts: Vec<Konst> = c.k.iter().map(|v| Konst::Bits(*v)).collect();
        for (u, &i) in &c.kstr {
            consts[i] = Konst::Str(u.clone());
        }
        for (text, &i) in &c.kbig {
            consts[i] = Konst::BigInt(text.clone());
        }
        // SAFETY: the constants the compile made for this function, one count each.
        drop(unsafe { Proto::new(String::new(), Vec::new(), c.k, 0, 1, Vec::new(), Vec::new()) });
        let flags = tsundere_core::func::GENERATOR | tsundere_core::func::ASYNC;
        let t = Template {
            code: c.code,
            consts,
            arrays: c.arrays,
            nregs: c.max,
            nparams: c.nparams,
            struct_fixups: c.struct_fixups,
            inline_fixups: c.inline_fixups,
            inlined: c.inlined,
            reads_this: false,
            hints: c.hints,
        };
        let t = Template { reads_this: t.only_reads_this(), ..t };
        let fits = c.upvals.is_empty() && c.handlers.is_empty() && !c.rest && c.flags & flags == 0 && t.nparams == params.len() && t.check();
        Ok(fits.then_some(t))
    }

    /// Puts the template `t` at a call's site: `w` the call's window (`this` at `w + 3`, its `n`
    /// arguments after it, the method read in `w`, where the result goes), the call as written
    /// the slow path. `false`: it cannot be put there (registers, constants), and nothing was
    /// emitted.
    pub(super) fn inline_method(&mut self, w: usize, n: usize, t: &Template, func: BytePos, span: Span) -> R<bool> {
        let base = w + 3;
        if base + t.nregs > REG_LIMIT || self.mark() != base + 1 + n {
            return Ok(false);
        }
        let Some(moved) = self.relocate(t, base, w, None)? else { return Ok(false) };
        let need = base + t.nregs;
        if need > self.mark() {
            let more = need - self.mark();
            self.alloc(more, span)?;
        }
        self.here();
        let guard = self.emit(enc_abc(Op::GuardFn, w as u32, 0, 0));
        self.emit(0);
        self.emit(0);
        self.f().inline_fixups.push((guard, func));
        self.emit(enc_abc(Op::CallM, w as u32, n as u32, 0));
        let over = self.jmp();
        let body = self.here();
        self.patch(Patch::Guard(guard), body)?;
        // The parameters the call does not pass.
        for j in n..t.nparams {
            self.emit(enc_abc(Op::LoadPrim, (base + 1 + j) as u32, 0, 0));
        }
        let exits = self.put_moved(moved, t, func);
        let end = self.here();
        for e in exits.into_iter().chain([over]) {
            self.patch(e, end)?;
        }
        Ok(true)
    }

    /// Puts the template `t` at a read `dst = R[obj].name` (`atom`): the getter's frame at the
    /// receiver when that is the top register (a temporary), else above the caller's registers:
    /// its `this` the receiver's register itself when the body only reads it (the receiver is a
    /// variable of the caller, which nothing of the body writes before its result), else a copy;
    /// the read as written the slow path. `false`: it cannot be put
    /// there, and nothing was emitted.
    pub(super) fn inline_getter(&mut self, dst: usize, obj: usize, atom: u32, t: &Template, func: BytePos, span: Span) -> R<bool> {
        let top = obj + 1 == self.mark() && !self.is_local_reg(obj);
        // The receiver's register as `this`: the frame's other registers start at the mark.
        let this = (!top && t.reads_this).then_some(obj);
        let base = match (top, this) {
            (true, _) => obj,
            (false, Some(_)) => self.mark() - 1,
            (false, None) => self.mark(),
        };
        if base + t.nregs > REG_LIMIT {
            return Ok(false);
        }
        let Some(moved) = self.relocate(t, base, dst, this)? else { return Ok(false) };
        let need = base + t.nregs;
        if need > self.mark() {
            let more = need - self.mark();
            self.alloc(more, span)?;
        }
        self.here();
        let guard = self.emit(enc_abc(Op::GuardGetter, obj as u32, 0, 0));
        self.emit(atom);
        for _ in 0..7 {
            self.emit(0);
        }
        self.f().inline_fixups.push((guard, func));
        self.get_prop(dst, obj, atom);
        let over = self.jmp();
        let body = self.here();
        self.patch(Patch::Guard(guard), body)?;
        if this.is_none() {
            self.mov(base, obj);
        }
        let exits = self.put_moved(moved, t, func);
        let end = self.here();
        for e in exits.into_iter().chain([over]) {
            self.patch(e, end)?;
        }
        Ok(true)
    }

    /// Emits a moved template's words, its fixups the function's: its returns' jumps.
    fn put_moved(&mut self, moved: Moved, t: &Template, func: BytePos) -> Vec<Patch> {
        let start = self.here();
        let f = self.f();
        f.inlined_words += moved.words.len();
        f.inlined.push(func);
        f.inlined.extend(t.inlined.iter().copied());
        f.code.extend(moved.words);
        f.struct_fixups.extend(moved.struct_fixups.into_iter().map(|(pc, c)| (start + pc, c)));
        f.hints.extend(moved.hints.into_iter().map(|(pc, k)| (start + pc, k)));
        f.inline_fixups.extend(moved.inline_fixups.into_iter().map(|(pc, c)| (start + pc, c)));
        moved.exits.into_iter().map(|e| Patch::Jmp(start + e)).collect()
    }

    /// The template's code for a frame at `base` of the function being compiled, its result into
    /// `result`: every register moved by `base`, every constant and array template the caller's,
    /// every jump to its instruction's new place; `this`, when given, is the caller's register the
    /// template's r0 is (`inline_getter`). A return is a move into `result` (none where the
    /// instruction before it, which nothing jumps past, computes its value: that one writes
    /// `result` itself) and a jump to patch past the site (none for the last instruction, which
    /// the site's end follows). `None`: an operand does not fit its field there (a constant past
    /// an 8-bit field, a register past 255).
    fn relocate(&mut self, t: &Template, base: usize, result: usize, this: Option<usize>) -> R<Option<Moved>> {
        let reg = |v: usize| if v == 0 { this.unwrap_or(base) } else { v + base };
        use opcode::{a, b, bx, c};
        let code = &t.code;
        let n = code.len();
        // The instructions' starts, and where jumps land: a return jumped to keeps its move.
        let mut starts = Vec::new();
        let mut landed = vec![false; n + 1];
        let mut pc = 0;
        while pc < n {
            let op = opcode::op_of(code[pc]);
            let len = opcode::len(op);
            starts.push(pc);
            let form = opcode::form(op);
            let to = if form.layout == Layout::J {
                Some(pc as i64 + 1 + opcode::sj(code[pc]) as i64)
            } else if form.aux == Aux::Jump {
                Some(pc as i64 + 2 + code[pc + 1] as i32 as i64)
            } else if form.aux.has_miss() {
                Some((pc + len) as i64 + code[pc + len - 1] as i32 as i64)
            } else {
                None
            };
            if let Some(to) = to.and_then(|t| usize::try_from(t).ok()).filter(|t| *t <= n) {
                landed[to] = true;
            }
            pc += len;
        }
        // The returns whose value the instruction before them writes into `result` instead.
        let mut into_result = vec![false; n];
        let mut no_move = vec![false; n];
        for k in 1..starts.len() {
            let (p, r) = (starts[k - 1], starts[k]);
            if opcode::op_of(code[r]) == Op::Ret && !landed[r] && writes_a(opcode::op_of(code[p])) && a(code[p]) == a(code[r]) {
                into_result[p] = true;
                no_move[r] = true;
            }
        }
        let last = starts.last().copied();
        // Where each instruction goes: a return is a move (or none) and a jump (none at the end).
        let mut at = vec![usize::MAX; n + 1];
        let mut to = 0;
        for &pc in &starts {
            let op = opcode::op_of(code[pc]);
            at[pc] = to;
            let jump = usize::from(Some(pc) != last);
            to += match op {
                Op::Ret => usize::from(!no_move[pc] && reg(a(code[pc])) != result) + jump,
                Op::RetUndef => 1 + jump,
                _ => opcode::len(op),
            };
        }
        at[n] = to;
        let target = |old: i64| -> Option<i64> { at.get(usize::try_from(old).ok()?).copied().filter(|t| *t != usize::MAX).map(|t| t as i64) };
        let mut kmap: Vec<Option<usize>> = (0..t.consts.len()).map(|_| None).collect();
        let mut words = Vec::with_capacity(to);
        let mut exits = Vec::new();
        for &pc in &starts {
            let i = code[pc];
            let op = opcode::op_of(i);
            let len = opcode::len(op);
            if denied(op) {
                return Ok(None);
            }
            let jump = Some(pc) != last;
            match op {
                Op::Ret | Op::RetUndef => {
                    if op == Op::RetUndef {
                        words.push(enc_abc(Op::LoadPrim, result as u32, 0, 0));
                    } else if !no_move[pc] && reg(a(i)) != result {
                        words.push(enc_abc(Op::Move, result as u32, reg(a(i)) as u32, 0));
                    }
                    if jump {
                        exits.push(words.len());
                        words.push(enc_j(Op::Jmp, 0));
                    }
                    continue;
                }
                _ => {}
            }
            let new = words.len();
            let form = opcode::form(op);
            // One operand field, moved: a register by the frame's place (the result's register for
            // the A of the instruction a return reads), a constant or a template the caller's
            // (`max`: the field's width).
            let mut field = |s: &mut Self, f: Field, v: usize, max: usize, is_a: bool| -> Option<usize> {
                let v = match f {
                    Field::Reg if is_a && into_result[pc] => result,
                    Field::Reg => reg(v),
                    Field::Konst => match kmap[v] {
                        Some(k) => k,
                        None => {
                            let k = s.template_konst(&t.consts[v])?;
                            kmap[v] = Some(k);
                            k
                        }
                    },
                    Field::Array => s.array_template(t.arrays.get(v)?.to_vec()).ok()? as usize,
                    Field::Func | Field::Up => return None,
                    Field::No | Field::Count | Field::Imm | Field::Mode | Field::Slot => v,
                };
                (v <= max).then_some(v)
            };
            let w0 = match form.layout {
                Layout::Abc(fa, fb, fc) => {
                    let (Some(x), Some(y), Some(z)) = (field(self, fa, a(i), 0xff, true), field(self, fb, b(i), 0xff, false), field(self, fc, c(i), 0xff, false)) else {
                        return Ok(None);
                    };
                    i & 0xff | (x as u32) << 8 | (y as u32) << 16 | (z as u32) << 24
                }
                Layout::Abx(fa, fbx) => {
                    let (Some(x), Some(y)) = (field(self, fa, a(i), 0xff, true), field(self, fbx, bx(i), 0xffff, false)) else { return Ok(None) };
                    i & 0xff | (x as u32) << 8 | (y as u32) << 16
                }
                Layout::J => {
                    let Some(to) = target(pc as i64 + 1 + opcode::sj(i) as i64) else { return Ok(None) };
                    enc_j(op, (to - (new as i64 + 1)) as i32)
                }
            };
            words.push(w0);
            words.extend_from_slice(&code[pc + 1..pc + len]);
            match form.aux {
                Aux::Jump => {
                    let Some(to) = target(pc as i64 + 2 + code[pc + 1] as i32 as i64) else { return Ok(None) };
                    words[new + 1] = (to - (new as i64 + 2)) as i32 as u32;
                }
                Aux::Key if code[pc + 1] & tsundere_core::interp::SUPER_KEY_REG != 0 => {
                    let r = reg((code[pc + 1] & 0xff) as usize);
                    if r > 0xff {
                        return Ok(None);
                    }
                    words[new + 1] = tsundere_core::interp::SUPER_KEY_REG | r as u32;
                }
                a if a.has_miss() => {
                    let Some(to) = target((pc + len) as i64 + code[pc + len - 1] as i32 as i64) else { return Ok(None) };
                    words[new + len - 1] = (to - (new + len) as i64) as i32 as u32;
                }
                _ => {}
            }
        }
        debug_assert_eq!(words.len(), to, "tsun: internal error: a template moved to another length");
        let place = |fixups: &[(usize, BytePos)]| fixups.iter().map(|&(pc, c)| (at[pc], c)).collect::<Vec<_>>();
        let hints = t.hints.iter().filter(|h| h.0 < n && at[h.0] != usize::MAX).map(|&(pc, k)| (at[pc], k)).collect();
        Ok(Some(Moved { words, exits, struct_fixups: place(&t.struct_fixups), inline_fixups: place(&t.inline_fixups), hints }))
    }

    /// The caller's index of a template's constant (`None` for a BigInt past the engine's size,
    /// which no template has: its own compile made it).
    fn template_konst(&mut self, k: &Konst) -> Option<usize> {
        match k {
            Konst::Bits(v) => Some(self.kidx(*v)),
            Konst::Str(u) => Some(self.kstr(u)),
            Konst::BigInt(text) => {
                if let Some(&i) = self.f().kbig.get(text) {
                    return Some(i);
                }
                let v = tsundere_core::build::bigint(text)?;
                let f = self.f();
                f.k.push(v);
                f.kbig.insert(text.clone(), f.k.len() - 1);
                Some(f.k.len() - 1)
            }
        }
    }

    /// The guards' functions, once every function is a proto (`module`): the proto the callee was
    /// compiled to; a callee never compiled (no class statement made it) leaves its guard jumps
    /// to the next word, on to the call or the read as written.
    pub(super) fn fix_inline_guards(&mut self) {
        for (f, pc, callee) in core::mem::take(&mut self.inline.fixups) {
            let proto = self.inline.protos.get(&callee).copied();
            let code = &mut self.protos[f].code;
            let len = opcode::len(opcode::op_of(code[pc]));
            match proto {
                Some(p) => code[pc + len - 2] = p as u32,
                // The call or the read as written, every time.
                None => code[pc..pc + len].fill(enc_j(Op::Jmp, 0)),
            }
        }
    }

    /// A method or getter of a class was made into the proto `proto` (`class::class_method`): what
    /// the guards of its inlined bodies name.
    pub(super) fn note_member_proto(&mut self, func: BytePos, proto: usize) {
        if self.inline.callees.contains_key(&func) {
            self.inline.protos.entry(func).or_insert(proto);
        }
    }
}

impl Template {
    /// Whether r0 is named only where an instruction reads that one register and writes nothing
    /// to it: the listed operands. Anything else (a write, a window or a run of registers that
    /// starts there, a key's register) keeps `this` a register of the template's own frame.
    fn only_reads_this(&self) -> bool {
        use Op::*;
        let code = &self.code;
        let mut pc = 0;
        while pc < code.len() {
            let i = code[pc];
            let op = opcode::op_of(i);
            let form = opcode::form(op);
            let (fa, fb, fc) = match form.layout {
                Layout::Abc(fa, fb, fc) => (fa, fb, fc),
                Layout::Abx(fa, _) => (fa, Field::No, Field::No),
                Layout::J => (Field::No, Field::No, Field::No),
            };
            let reads_a = matches!(op, Ret | GuardGetter | SetProp | SetFieldD);
            let reads_b = matches!(op, Move | GetProp | GetFieldD | GetFieldNF | GetFieldNW | GetPropN | GetElem | GetElemI | GetElemFN | GetElemFNI);
            if fa == Field::Reg && opcode::a(i) == 0 && !reads_a
                || fb == Field::Reg && opcode::b(i) == 0 && !reads_b
                || fc == Field::Reg && opcode::c(i) == 0
                || form.aux == Aux::Key && code[pc + 1] & tsundere_core::interp::SUPER_KEY_REG != 0 && code[pc + 1] & 0xff == 0
            {
                return false;
            }
            pc += opcode::len(op);
        }
        true
    }

    /// What the template's code says of it: few enough instructions and registers, none of
    /// `denied`'s.
    fn check(&self) -> bool {
        let mut count = 0;
        let mut pc = 0;
        while pc < self.code.len() {
            let op = opcode::op_of(self.code[pc]);
            if denied(op) {
                return false;
            }
            count += 1;
            pc += opcode::len(op);
        }
        count <= max_body() && self.nregs <= MAX_FRAME
    }
}

/// The candidates of the class `c` (its own name `inner`), made by the module's statement `stmt`:
/// its methods and getters that pass `plain`.
fn candidates(c: &Class, inner: Option<&str>, stmt: usize, out: &mut HashMap<BytePos, Rc<Callee>>) {
    for m in &c.body {
        let ClassMember::Method(cm) = m else { continue };
        let kind = match cm.kind {
            MethodKind::Method => TargetKind::Method,
            MethodKind::Getter => TargetKind::Getter,
            MethodKind::Setter => continue,
        };
        if cm.is_abstract || !plain(&cm.function, inner) {
            continue;
        }
        let base = key_name(&cm.key).unwrap_or_else(|| "<method>".into());
        let name = if kind == TargetKind::Getter { format!("get {base}") } else { base };
        let callee = Callee { func: (*cm.function).clone(), kind, is_static: cm.is_static, class: c.span.lo, stmt, name };
        out.insert(cm.function.span.lo, Rc::new(callee));
    }
}
