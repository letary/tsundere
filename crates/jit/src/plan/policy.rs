//! What is compiled, and when: the looks at a function that make no plan (a typed instruction, a
//! loop, its size) and what its calls of interpreted functions cost it.

use super::*;

/// The typed instructions of the function, reachable or not.
pub fn typed_in(p: &Proto) -> usize {
    let mut n = 0;
    let mut pc = 0;
    while pc < p.code.len() {
        let w = opcode::generic(p.code[pc]);
        n += classify(w, p).typed() as usize;
        pc += opcode::len(opcode::op_of(w));
    }
    n
}

/// Whether `analyze` may compile `p`, by a look at its instructions that makes no plan: an
/// instruction that counts as typed there, a constructor of a class with typed fields, a typed function. Only a
/// function of none of these is refused for sure ("no typed opcode"), and never waited for.
pub fn may_compile(p: &Proto) -> bool {
    if typed_class(p) || p.sig.as_ref().is_some_and(|s| s.typed()) {
        return true;
    }
    let mut pc = 0;
    while pc < p.code.len() {
        let w = opcode::generic(p.code[pc]);
        let op = opcode::op_of(w);
        if classify(w, p).typed() || matches!(op, Op::NewStruct | Op::GetElems) {
            return true;
        }
        pc += opcode::len(op);
    }
    false
}

/// Whether `p` is the constructor of a class whose layout has a field of a number kind
/// (`Proto::layout_fields`; docs/language.md, "Typed fields"): its fields' definitions and its
/// stores are converting stores into a typed layout's slots, which `analyze` counts as typed (the
/// equivalent of what the struct classes' constructors were, which were compiled whatever they
/// did).
pub fn typed_class(p: &Proto) -> bool {
    p.flags & tsundere_core::func::CLASS != 0 && p.layout_fields.iter().any(|f| f.1 != tsundere_core::Ty::Dyn)
}

/// Whether `p` has a loop: a cycle of its instructions' edges (fall through, jump, miss, a `try`'s
/// handler), which compiled code can only run when it is entered at the function's start (there
/// is no entry into compiled code in the middle of a function). A jump back is not one by itself:
/// a miss's stub after its statement (a `NewStruct`'s `new` as written, a converting read's call)
/// jumps back to the instruction after the guard, which does not lead to the stub again. Every
/// cycle has a jump back, so a function without one is answered at once.
pub fn has_loop(p: &Proto) -> bool {
    let code = &p.code;
    let mut pcs = Vec::new();
    let mut back = false;
    let mut pc = 0;
    while pc < code.len() {
        let op = opcode::op_of(opcode::generic(code[pc]));
        pcs.push(pc);
        back |= matches!(jump_target(code, pc, op), Ok(Some(t)) if t <= pc);
        pc += opcode::len(op);
    }
    if !back {
        return false;
    }
    // The successors of the instruction at `pcs[n]`, by index; a target that is no instruction's
    // start (a wrong one: the verifier refuses it) counts as a loop, as before.
    let index = |pc: usize| pcs.binary_search(&pc).ok();
    let succ = |n: usize, out: &mut Vec<Option<usize>>| {
        out.clear();
        let pc = pcs[n];
        let w = opcode::generic(code[pc]);
        let op = opcode::op_of(w);
        let ends = matches!(classify(w, p), Class::Jmp | Class::Ret | Class::RetUndef) || matches!(op, Op::Throw | Op::Halt);
        if !ends && n + 1 < pcs.len() {
            out.push(Some(n + 1));
        }
        match jump_target(code, pc, op) {
            Ok(Some(t)) => out.push(index(t)),
            Ok(None) => {}
            Err(_) => out.push(None),
        }
        for h in p.handlers.iter().filter(|h| (h.start as usize) <= pc && pc < h.end as usize) {
            out.push(index(h.target as usize));
        }
    };
    // A depth-first walk from every instruction: an edge to one on the walk's path closes a cycle.
    const NEW: u8 = 0;
    const ON_PATH: u8 = 1;
    const DONE: u8 = 2;
    let mut state = vec![NEW; pcs.len()];
    let mut stack: Vec<(usize, Vec<Option<usize>>, usize)> = Vec::new();
    for root in 0..pcs.len() {
        if state[root] != NEW {
            continue;
        }
        let mut s = Vec::new();
        succ(root, &mut s);
        state[root] = ON_PATH;
        stack.push((root, s, 0));
        while let Some((n, s, k)) = stack.last_mut() {
            let Some(&next) = s.get(*k) else {
                state[*n] = DONE;
                stack.pop();
                continue;
            };
            *k += 1;
            let Some(m) = next else { return true };
            match state[m] {
                ON_PATH => return true,
                NEW => {
                    let mut s = Vec::new();
                    succ(m, &mut s);
                    state[m] = ON_PATH;
                    stack.push((m, s, 0));
                }
                _ => {}
            }
        }
    }
    false
}

/// What compiled code saves of the interpreter's instructions, in typed instructions' worth (about
/// 8 instructions each, x64): a host import's typed call (`CallI`, about 190: 246 interpreted, 55
/// by its raw entry), and what a call of a function that stays interpreted costs it (a nested run
/// of the interpreter, about 60 more than the interpreter's call): `analyze`, `interpreted_calls`.
pub(super) const CALLI_WORTH: usize = 24;

pub(super) const NESTED_COST: usize = 8;

/// The calls among `ins` (in pc order) that will run the interpreter nested: a `Call` whose callee
/// the instructions before it in its block read from a module slot that holds, when the function
/// is compiled, a closure of a function the JIT does not compile (`may_compile` false, or refused
/// already). Only the calls before the function's first branch, which every call of it makes: one
/// on a path of a branch may be the path a program never takes (a setter's `typeof v ===
/// "number"` with the helpers' calls in its other branch). None in a function with a loop
/// (`has_loop`: a miss's stub's jump back is none): a loop
/// compiled saves more of the interpreter's work than its typed instructions say (its moves,
/// reads and jumps inline), and it ran faster compiled with a call of an interpreted function in
/// it (an empty one: 287 instructions an iteration, 324 interpreted). Only a hint for the
/// planner, as `natives` is: the slot may hold another later.
pub(super) fn interpreted_calls(ins: &[Ins], p: &Proto) -> usize {
    let nregs = p.nregs as usize;
    if has_loop(p) {
        return 0;
    }
    let branch = |i: &Ins| {
        matches!(
            i.class,
            Class::Jmp | Class::JF(_) | Class::JW(_) | Class::Truthy { .. } | Class::Nil { .. } | Class::TypeIs { .. } | Class::Eq { .. } | Class::Cmp(_) | Class::LooseEq { .. }
        ) || (i.class == Class::Step && i.target.is_some())
    };
    let first_branch = ins.iter().position(branch).unwrap_or(ins.len());
    let mut n = 0;
    for (k, i) in ins.iter().enumerate() {
        if i.op() != Op::Call || k >= first_branch {
            continue;
        }
        let a = i.a();
        let Some(def) = ins[..k].iter().rev().take_while(|j| !j.ends_block()).find(|j| use_def(j.w, p, nregs).def_fall.has(a)) else { continue };
        if def.class != Class::GetMod || def.a() != a {
            continue;
        }
        // SAFETY: the slot's value is alive while the module is; a closure's function is.
        let Some(f) = (unsafe { tsundere_core::interp::jit::closure_function(tsundere_core::interp::jit::module_slot_value(p, opcode::bx(def.w))) }) else { continue };
        let f = unsafe { &*f };
        let refused = matches!(tsundere_core::interp::jit::compiled(f), (true, None));
        // A small one is compiled for its callers once this one calls it (`compile_callee`).
        let later = tsundere_core::interp::jit::callee_direct(f) && small_callee(f);
        if (refused || !may_compile(f)) && !later {
            n += 1;
        }
    }
    n
}

/// The most instructions of a function compiled for its compiled callers whatever they are
/// (`compile_callee`): an untyped helper (`(v) => v.x ?? v[0]`), which a compiled caller then enters
/// directly, where its call of an interpreted function is a nested run of the interpreter.
pub const SMALL_CALLEE: usize = 32;

/// Whether `p` has at most `SMALL_CALLEE` instructions.
pub fn small_callee(p: &Proto) -> bool {
    let (mut n, mut pc) = (0, 0);
    while pc < p.code.len() {
        n += 1;
        if n > SMALL_CALLEE {
            return false;
        }
        pc += opcode::len(opcode::op_of(opcode::generic(p.code[pc])));
    }
    true
}
