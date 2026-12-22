//! What the plan finds at its sites when the function is compiled: receivers that hold one
//! value throughout, the natives and intrinsics compiled code computes itself, the direct calls.

use super::*;

/// The registers that hold what they held at the entry wherever compiled code runs: `this` and the
/// parameters (which arrive in the frame) that no instruction compiled code executes writes. A
/// step that may write any register, and a call or `new` whose window holds the register (it is
/// dead after them), count as writes; an instruction compiled code leaves at does not (the
/// interpreter runs it, and compiled code never resumes in that activation). Of those, the ones an
/// element access reads as its array. A typed array's kind, element type, data and length never
/// change while it lives (no buffer moves, shrinks or detaches: `typedarray.rs`), so what compiled
/// code finds of such a register at its entry holds throughout (codegen, `facts`): the image
/// loops' arrays are parameters, tested once instead of at every access.
pub(super) fn invariant_receivers(plan: &Plan, p: &Proto) -> Vec<usize> {
    let nregs = p.nregs as usize;
    let mut written = Regs::default();
    let mut recv = Regs::default();
    for i in &plan.ins {
        match i.class {
            Class::Exit | Class::Ret | Class::RetUndef => continue,
            Class::Call | Class::New | Class::NewStruct | Class::CallI { .. } => (i.a()..nregs).for_each(|r| written.add(r)),
            Class::Step if effects(i.w).all => return Vec::new(),
            Class::GetTyped(_) | Class::GetNum { .. } | Class::GetElem { .. } | Class::GetElemField { .. } => recv.add(i.b()),
            Class::SetTyped(_) | Class::SetNum { .. } | Class::SetElem => recv.add(i.a()),
            _ => {}
        }
        let ud = use_def(i.w, p, nregs);
        written.union(&ud.def_fall);
        written.union(&ud.def_jump);
    }
    (0..=p.nparams as usize).filter(|&r| r < nregs && recv.has(r) && !written.has(r)).collect()
}

/// The last instruction of the block's range `r` before `n` that writes R[`reg`] (or may write any
/// register), if it is the one that does.
pub(super) fn def_before<'a>(plan: &'a Plan, p: &Proto, r: core::ops::Range<usize>, n: usize, reg: usize) -> Option<&'a Ins> {
    plan.ins[r.start..n].iter().rev().find(|j| {
        let ud = use_def(j.w, p, p.nregs as usize);
        ud.def_fall.has(reg) || (ud.uses == Regs::all(p.nregs as usize))
    })
}

/// The calls of typed arrays' builtins compiled code makes in a form of its own (`NativeCall`): a
/// `CallM` of one argument whose callee was read in the same block as a property named `from` or
/// `set`, a `NewSelf` of one argument whose callee was read from a module slot that holds one of
/// the realm's typed arrays' constructors now.
pub(super) fn natives(plan: &Plan, p: &Proto) -> HashMap<usize, NativeCall> {
    use tsundere_core::interp::jit::{Builtin, builtin_function, module_slot_value, native_function, typed_constructor_elem};
    let mut out = HashMap::new();
    for bi in 0..plan.starts.len() {
        let r = plan.range(bi);
        for n in r.clone() {
            let i = &plan.ins[n];
            if i.b() != 1 || !matches!(i.op(), Op::CallM | Op::NewSelf) {
                continue;
            }
            let Some(def) = def_before(plan, p, r.clone(), n, i.a()) else { continue };
            if def.a() != i.a() {
                continue;
            }
            if i.op() == Op::CallM && def.class == Class::GetProp {
                let call = match tsundere_core::interp::jit::atom_name(p.code[def.pc + 1]).as_str() {
                    "from" => match (builtin_function(Builtin::TypedFrom), builtin_function(Builtin::ArrayFrom)) {
                        (None, None) => continue,
                        (t, a) => NativeCall::From(t.unwrap_or(0), a.unwrap_or(0)),
                    },
                    "set" => match builtin_function(Builtin::TypedSet) {
                        Some(f) => NativeCall::Set(f),
                        None => continue,
                    },
                    _ => continue,
                };
                out.insert(i.pc, call);
            } else if i.op() == Op::NewSelf && def.class == Class::GetMod {
                // SAFETY: the slot's value is alive while the module is.
                let Some(f) = (unsafe { native_function(module_slot_value(p, opcode::bx(def.w))) }) else { continue };
                let Some(elem) = typed_constructor_elem(f) else { continue };
                let len = def_before(plan, p, r.clone(), n, i.a() + 4).filter(|d| d.class == Class::LoadI && d.a() == i.a() + 4).map(|d| opcode::sbx(d.w));
                out.insert(i.pc, NativeCall::NewTyped { f, elem, len });
            }
        }
    }
    out
}

/// The calls compiled code makes itself (`Direct`): every `Call` and `CallM` but those of a `Math`
/// function or a typed array's builtin compiled code tries first (`intrinsics`, `natives`). A call
/// whose callee the block read last from a typed function's module slot calls that function.
pub(super) fn direct_calls(plan: &Plan, p: &Proto) -> HashMap<usize, Direct> {
    let mut out = HashMap::new();
    for bi in 0..plan.starts.len() {
        let r = plan.range(bi);
        for n in r.clone() {
            let i = &plan.ins[n];
            if i.class != Class::Call || plan.intrinsics.contains_key(&i.pc) || plan.natives.contains_key(&i.pc) {
                continue;
            }
            let mut d = Direct { callee: None, ret: Ty::Dyn, host: None };
            // SAFETY (both): a function of the module, which lives as long as `p`.
            if i.op() == Op::CallT
                && let Some(f) = tsundere_core::interp::jit::slot_function(p, opcode::bx(i.w))
                && let Some(sig) = unsafe { (*f).sig.as_ref() }
            {
                d = Direct { callee: Some(f), ret: sig.ret, host: None };
            } else if i.op() == Op::Call
                && let Some(def) = def_before(plan, p, r.clone(), n, i.a())
                && def.class == Class::GetMod
                && def.a() == i.a()
                && let Some(f) = tsundere_core::interp::jit::slot_function(p, opcode::bx(def.w))
                && let Some(sig) = unsafe { (*f).sig.as_ref() }
                && sig.params.len() == i.b()
            {
                d = Direct { callee: Some(f), ret: sig.ret, host: None };
            } else if i.op() == Op::Call
                && let Some(def) = def_before(plan, p, r.clone(), n, i.a())
                && def.class == Class::GetMod
                && def.a() == i.a()
                && let Some(t) = tsundere_core::interp::jit::import_target(p, opcode::bx(def.w))
            {
                d.host = Some(t);
            }
            out.insert(i.pc, d);
        }
    }
    out
}

/// The `CallM`s whose callee compiled code does not know (`direct_calls`: no callee, no host
/// function) that called a builtin whose read compiled code makes itself (`Plan::quick`: the
/// site's record names its mark, `crate::inline::native_at`), and the ones that may yet be found to
/// (no record yet: `Plan::quick_open`), which record what they call (`Plan::record`) and make the
/// code ask to be compiled again (`Plan::inline_pending`, the JIT's `retier`). A site's record is
/// shared by every copy of its function's code, a body's sites are their function's
/// (`inline.rs`). Not with `TSUN_DERE_QUICK=0`, nor without guesses (no code is compiled again).
pub(super) fn quick_calls(plan: &mut Plan, p: &Proto) {
    if !quick() {
        return;
    }
    for i in &plan.ins {
        if i.class != Class::Call || i.op() != Op::CallM || !plan.direct.get(&i.pc).is_some_and(|d| d.callee.is_none() && d.host.is_none()) {
            continue;
        }
        // What the interpreter saw there before the function was compiled (`CallH`'s mark): the
        // builtin, with no record to wait for; natives of other kinds, nothing to find.
        match tsundere_core::interp::callh_mark(p.code[i.pc]) {
            0 => {}
            m if tsundere_core::interp::jit::quick_fn(m as u8).is_some() => {
                plan.quick.insert(i.pc, m as u8);
                continue;
            }
            _ => continue,
        }
        match crate::inline::native_at(p, i.pc) {
            Some(Some(mark)) => {
                plan.quick.insert(i.pc, mark);
            }
            Some(None) => {
                plan.quick_open.push(i.pc);
                plan.record.insert(i.pc);
                plan.inline_pending = true;
            }
            None => {}
        }
    }
}

/// `TSUN_DERE_QUICK=0`: every call of a builtin is the VM's call, as before (a comparison:
/// docs/jit.md, "Reads of a map"). Read once.
pub fn quick() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_DERE_QUICK").as_deref() != Ok("0") && guessing())
}

/// The sites of `plan` (of `p`) and of its bodies, down every level, that may yet be found to call
/// a builtin compiled code reads itself (`Plan::quick_open`): each its function and pc.
pub fn quick_open_of(plan: &Plan, p: &Proto) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = plan.quick_open.iter().map(|&pc| (p as *const Proto as usize, pc)).collect();
    for b in plan.inlines.values().flat_map(|s| &s.bodies) {
        // SAFETY: a function some closure had, which lives as long as its module (held: `inline::hold`).
        out.extend(quick_open_of(&b.plan, unsafe { &*b.proto }));
    }
    out
}

/// What `TSUN_DERE_LOG` says of the quick calls of `plan`: `Map.get@pc` for each, a body's with its
/// function in brackets (`Map.get@3 [in f]`).
pub fn describe_quick(plan: &Plan) -> String {
    fn walk(plan: &Plan, within: Option<&str>, out: &mut Vec<String>) {
        let mut pcs: Vec<(&usize, &u8)> = plan.quick.iter().collect();
        pcs.sort();
        for (pc, &m) in pcs {
            let name = match m {
                tsundere_core::interp::jit::quick::MAP_GET => "Map.get",
                tsundere_core::interp::jit::quick::MAP_HAS => "Map.has",
                _ => "Set.has",
            };
            out.push(match within {
                Some(f) => format!("{name}@{pc} [in {f}]"),
                None => format!("{name}@{pc}"),
            });
        }
        for b in plan.inlines.values().flat_map(|s| &s.bodies) {
            // SAFETY: as in `quick_open_of`.
            let name = unsafe { &(*b.proto).name };
            walk(&b.plan, Some(if name.is_empty() { "<anonymous>" } else { name.as_str() }), out);
        }
    }
    let mut out = Vec::new();
    walk(plan, None, &mut out);
    out.join(", ")
}

/// The calls whose callee was read as a property named like a `Math` function this compiler
/// computes itself (`MathFn`), with as many arguments as it takes: the last instruction before the
/// call that writes the callee, in its block or, when none there does, before it in the code
/// (`Math.sqrt(...)` of a struct method, whose argument's reads have a miss path between). Only a
/// hint: at run time the callee must be the builtin itself (its `Native::f`), or the call is made.
pub(super) fn intrinsics(plan: &Plan, p: &Proto) -> HashMap<usize, Intrinsic> {
    let mut out = HashMap::new();
    for bi in 0..plan.starts.len() {
        let r = plan.range(bi);
        for n in r.clone() {
            let i = &plan.ins[n];
            // `CallT` reads no callee from R[A].
            if !matches!(i.op(), Op::Call | Op::CallM) {
                continue;
            }
            let a = i.a();
            let writes = |j: &&Ins| {
                let ud = use_def(j.w, p, p.nregs as usize);
                ud.def_fall.has(a) || ud.def_jump.has(a) || (ud.uses == Regs::all(p.nregs as usize))
            };
            let Some(def) = plan.ins[..n].iter().rev().find(writes) else {
                continue;
            };
            if def.class != Class::GetProp || def.a() != a {
                continue;
            }
            let name = tsundere_core::interp::jit::atom_name(p.code[def.pc + 1]);
            let Some(f) = MathFn::of(&name) else { continue };
            if f.arity() != i.b() {
                continue;
            }
            if let Some(native) = tsundere_core::interp::jit::math_function(&name) {
                out.insert(i.pc, Intrinsic { f, native });
            }
        }
    }
    out
}
