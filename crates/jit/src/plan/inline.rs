//! The callees compiled into a function's code (docs/jit.md, "Inlined callees"): at which calls,
//! which functions, and each one's plan, made for the call's `this` and arguments as the caller
//! holds them there.
//!
//! A site is one whose callee the code does not know when it is compiled (`Direct` with no callee
//! and no host function: a method, a value called), a `Call` or a `CallM`, whose record
//! (`crate::inline::Seen`) names at most `WIDTH` functions. Each of them that may be inlined
//! (`inlinable`) is planned as a function of its own (`analyze_body`: its entry state is the call's,
//! not a frame's), its sites in turn up to `DEPTH` levels down, all of them within `BUDGET`
//! instructions of the function compiled.

use super::*;
use std::cell::RefCell;
use std::collections::HashSet;

/// A callee compiled into its caller at a site: its function, its plan, and where its `this`
/// and its arguments come from (the caller's registers; `this` of a `Call` is undefined: none).
pub struct Body {
    pub proto: *const Proto,
    pub plan: Plan,
    pub this: Option<usize>,
    pub args: Vec<usize>,
}

/// An inlined site: its bodies, tested in turn; the functions it saw that are not inlined
/// (`known`: a closure of one is no miss); its path, the pcs from the function compiled down to
/// the call (the site's name in the JIT's records, lib.rs `Watch`).
pub struct Site {
    pub bodies: Vec<Body>,
    pub known: Vec<*const Proto>,
    pub path: Vec<u32>,
}

/// The most instructions of a function inlined (reachable from its start), its levels (a body's
/// own sites inlined, and theirs), and the instructions of every body of one function compiled.
pub fn most() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("TSUN_DERE_INLINE_MOST").ok().and_then(|v| v.parse().ok()).unwrap_or(MOST))
}
pub const MOST: usize = 40;
pub const DEPTH: usize = 2;
pub const BUDGET: usize = 160;

/// What the JIT knows of the function being compiled that decides its inlined callees (lib.rs
/// `Watch`), set around its compile.
#[derive(Default, Clone)]
pub struct Known {
    /// The guesses given up inside bodies (the JIT's `left`): a site's path and a pc of the callee.
    pub generic: HashSet<(Vec<u32>, usize)>,
    /// The sites an earlier version of its code inlined: compiled with bodies again whatever
    /// their calls (`crate::inline::hot`).
    pub inlined: HashSet<Vec<u32>>,
    /// Every guess was given up (`generic(usize::MAX)`): nothing is inlined either.
    pub none: bool,
}

thread_local! {
    pub static KNOWN: RefCell<Known> = RefCell::new(Known::default());
}

/// The callees compiled into `plan`, the plan of `p` (the function compiled): `Plan::inlines` of
/// it and of each body, down to `DEPTH`.
pub fn plan_inlines(plan: &mut Plan, p: &Proto) {
    let known = KNOWN.with(|k| k.borrow().clone());
    if known.none || !crate::inline::on() {
        return;
    }
    let mut budget = BUDGET;
    sites(plan, p, &[], &[p as *const Proto], &known, &mut budget);
}

fn sites(plan: &mut Plan, p: &Proto, path: &[u32], chain: &[*const Proto], known: &Known, budget: &mut usize) {
    let mut pcs: Vec<usize> = plan.direct.iter().filter(|(_, d)| d.callee.is_none() && d.host.is_none()).map(|(&pc, _)| pc).collect();
    pcs.sort_unstable();
    for pc in pcs {
        let Some(n) = plan.ins.iter().position(|i| i.pc == pc) else { continue };
        let i = &plan.ins[n];
        if !matches!(i.op(), Op::Call | Op::CallM) {
            continue;
        }
        let (a, nargs) = (i.a(), i.b());
        if a + 4 + nargs > p.nregs as usize {
            continue;
        }
        let mut at = path.to_vec();
        at.push(pc as u32);
        // A site with no record yet may come to have one; one that saw too many functions not.
        // Its record is kept up to date by the code only while that may change what is compiled
        // here (`Plan::record`).
        let Some((seen, calls)) = crate::inline::seen_at(p, pc) else {
            if crate::inline::seen_none(p, pc) {
                plan.inline_pending = true;
                plan.record.insert(pc);
            }
            continue;
        };
        let (ok, other): (Vec<*const Proto>, Vec<*const Proto>) = seen.into_iter().partition(|&q| inlinable(q, nargs, chain));
        if ok.is_empty() {
            continue;
        }
        // Not yet called as often as compiling its bodies is worth (`crate::inline::hot`), unless
        // an earlier version of the code had them.
        let size: usize = ok.iter().map(|&q| instructions(unsafe { &*q })).sum();
        if !known.inlined.contains(&at) && !crate::inline::hot(calls, size) {
            plan.inline_pending = true;
            plan.record.insert(pc);
            continue;
        }
        let st = state_at(plan, p, n);
        let this = (i.op() == Op::CallM).then_some(a + 3);
        let args: Vec<usize> = (a + 4..a + 4 + nargs).collect();
        let mut bodies = Vec::new();
        let mut skipped = other;
        for q in ok {
            // SAFETY: a function some closure the site called had, which lives as long as its module.
            let qp = unsafe { &*q };
            let entry = entry_reps(qp, &st, this, &args);
            let generic: HashSet<usize> = known.generic.iter().filter(|(s, _)| *s == at).map(|(_, x)| *x).collect();
            let planned = GENERIC.with(|g| {
                let before = g.replace(generic);
                let r = analyze_in(qp, Some(&entry));
                g.replace(before);
                r
            });
            let Ok(mut bp) = planned else {
                skipped.push(q);
                continue;
            };
            if bp.ins.len() > *budget {
                skipped.push(q);
                continue;
            }
            *budget -= bp.ins.len();
            if chain.len() < DEPTH {
                let mut deeper = chain.to_vec();
                deeper.push(q);
                sites(&mut bp, qp, &at, &deeper, known, budget);
                plan.inline_pending |= bp.inline_pending;
            }
            bodies.push(Body { proto: q, plan: bp, this, args: args.clone() });
        }
        if !bodies.is_empty() {
            plan.inlines.insert(pc, Site { bodies, known: skipped, path: at });
            plan.record.insert(pc);
        }
    }
}

/// Whether a closure of `q` called with `nargs` arguments from the functions of `chain` (the one
/// compiled first) may be compiled into its caller: a plain function (no rest parameter, no
/// generator or async function, no class constructor and no `new.target`, which a call of it
/// would have to build a frame for), of no typed signature (its closures are called through
/// its slot), no handler of its own (a `catch` runs interpreted), exactly the call's arguments as
/// its parameters, at most `MOST` instructions, and none of the functions it is inlined into (a
/// recursion stays a call).
pub fn inlinable(q: *const Proto, nargs: usize, chain: &[*const Proto]) -> bool {
    use tsundere_core::func::{ASYNC, CLASS, DERIVED, FORWARD, GENERATOR, NEW_TARGET};
    if q.is_null() || chain.contains(&q) {
        return false;
    }
    // SAFETY: a function some closure had, which lives as long as its module.
    let q = unsafe { &*q };
    !q.rest
        && q.flags & (CLASS | DERIVED | FORWARD | NEW_TARGET | GENERATOR | ASYNC) == 0
        && q.handlers.is_empty()
        && q.sig.is_none()
        && q.nparams as usize == nargs
        && instructions(q) <= most()
}

/// The instructions of `q`'s code, reachable or not.
pub fn instructions(q: &Proto) -> usize {
    let (mut n, mut pc) = (0, 0);
    while pc < q.code.len() {
        n += 1;
        pc += opcode::len(opcode::op_of(opcode::generic(q.code[pc])));
    }
    n
}

/// The state before the instruction `n` of `plan` (of `p`) as code generation has it when it
/// makes the instruction, a call: its block's entry stepped through the instructions before it,
/// the dead uncounted registers forgotten, and (a call keeps none) every uncounted one kept.
fn state_at(plan: &Plan, p: &Proto, n: usize) -> State {
    let bi = plan.starts.partition_point(|&s| s <= n) - 1;
    let mut st = plan.block_in[bi].clone();
    for k in plan.starts[bi]..n {
        let i = &plan.ins[k];
        st.drop_dead(&plan.live[&i.pc]);
        let _ = step(&mut st, i, p, false);
    }
    st.drop_dead(&plan.live[&plan.ins[n].pc]);
    for r in st.rep.iter_mut() {
        if *r == Rep::Borrowed {
            *r = Rep::Loaded;
        }
    }
    st
}

/// The representations a body of `q` starts with: `this` and the parameters as the caller holds
/// them (a number in a machine register stays one; a value the frame holds moves to the body's
/// frame, `Loaded` there), `this` of a `Call` undefined (`Boxed`); every other register the
/// frame's, unwritten.
fn entry_reps(q: &Proto, st: &State, this: Option<usize>, args: &[usize]) -> Vec<Rep> {
    let from = |r: usize| match st.rep[r] {
        Rep::Int => Rep::Int,
        Rep::Float => Rep::Float,
        Rep::Boxed => Rep::Boxed,
        _ => Rep::Loaded,
    };
    let mut reps = vec![Rep::Frame; q.nregs as usize];
    reps[0] = this.map_or(Rep::Boxed, from);
    for (j, &r) in args.iter().enumerate() {
        reps[1 + j] = from(r);
    }
    reps
}

/// How many instructions the bodies of `plan` hold, down every level.
pub fn inlined(plan: &Plan) -> usize {
    plan.inlines.values().flat_map(|s| &s.bodies).map(|b| b.plan.ins.len() + inlined(&b.plan)).sum()
}

/// What `TSUN_DERE_LOG` says of the bodies of `plan`: `callee@pc` for each, its own in brackets.
pub fn describe(plan: &Plan) -> String {
    let mut pcs: Vec<&usize> = plan.inlines.keys().collect();
    pcs.sort();
    let mut out = Vec::new();
    for pc in pcs {
        for b in &plan.inlines[pc].bodies {
            // SAFETY: as in `sites`.
            let name = unsafe { &(*b.proto).name };
            let name = if name.is_empty() { "<anonymous>" } else { name.as_str() };
            let inner = describe(&b.plan);
            out.push(if inner.is_empty() { format!("{name}@{pc}") } else { format!("{name}@{pc} [{inner}]") });
        }
    }
    out.join(", ")
}
