//! The objects a caller makes for its inlined callees (docs/jit.md, "Objects made for a body").
//!
//! **What the caller knows.** A register holds a *fresh* instance where every path to here passed
//! the `NewStruct` that made it (its fall-through: the instance made, of the class the instruction
//! names) and no instruction since read or wrote the register (`fresh`). No other place holds such
//! an instance, so no code of the program can reach it, whatever code runs: its shape is still the
//! one `NewStruct` gave it, the layout of exactly the class's own fields (`Proto::inst_whole`),
//! field `j` of `Proto::layout_fields` in inline slot `j`, holding a value of its kind.
//!
//! **What a body is told** (`Fact`). An argument of an inlined call that is fresh there is a
//! parameter of each body whose class is known at the body's entry. The body's field accesses of
//! it (`fields::site`) of a field of that layout, of the kind the access needs, read or write slot
//! `j` with no proof (`known`), for as long as the register holds that value and nothing but such
//! an access read it: any other read may hand the object to code (a call, a store, a closure).
//!
//! **What is not made** (`removable`). An instance made only to be passed to the bodies of the
//! call right after it, whose class has only number fields (`F64`, `I32`: no reference, no
//! count but its prototype's), and which no body lets go: in every body the parameter is never
//! written (nor is its slot inside a call's window) and every instruction that reads it is a
//! field access of that layout's, or an exit (the interpreter goes on with the object made).
//! Then the instance is no cell: its fields are the caller's numbers in variables, the bodies'
//! accesses read and write them, and it is made (`codegen`, `materialize`) only where compiled
//! code hands the frame to the interpreter or calls something else at the site.

use super::*;
use std::cell::RefCell;
use tsundere_core::interp::jit::{FIELD_F64, FIELD_I32, FIELD_READ};

/// A parameter of a body that holds, at the body's entry, a fresh instance of `class` (a
/// `NewStruct`'s constructor) its caller made.
#[derive(Clone, Copy, Debug)]
pub struct Fact {
    pub reg: usize,
    pub class: *const Proto,
}

thread_local! {
    /// The facts of the body being planned (`inline.rs` sets them around its plan; `fields.rs`
    /// reads them).
    pub(super) static FACTS: RefCell<Vec<Fact>> = const { RefCell::new(Vec::new()) };
}

/// `TSUN_DERE_SCALAR=0`: every instance is made (a comparison); `TSUN_DERE_KNOWN=0`: and no body is
/// told what its caller made. Read once.
pub fn removing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_DERE_SCALAR").as_deref() != Ok("0") && knowing())
}

pub fn knowing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_DERE_KNOWN").as_deref() != Ok("0"))
}

/// For each register, the index in `plan.ins` of the `NewStruct` whose instance it holds fresh.
type Fresh = Vec<Option<usize>>;

/// One instruction (the `n`th of the plan): the state on its fall-through edge in `st`, the one
/// on its jump edge returned. A register it reads, or writes on an edge, is no longer fresh there
/// (a call's window holds its arguments: read); a `NewStruct`'s R[C] is, on its fall-through.
fn step_fresh(st: &mut Fresh, n: usize, i: &Ins, p: &Proto) -> Fresh {
    let nregs = st.len();
    let mut ud = use_def(i.w, p, nregs);
    if let Some(r) = key_reg(&p.code, i.pc) {
        ud.uses.add(r);
    }
    let mut jump = st.clone();
    for r in 0..nregs {
        if ud.uses.has(r) || ud.def_fall.has(r) {
            st[r] = None;
        }
        if ud.uses.has(r) || ud.def_jump.has(r) {
            jump[r] = None;
        }
    }
    // Everything above a call's callee slot is dead after it.
    if matches!(i.class, Class::Call | Class::New | Class::CallI { .. }) {
        for r in i.a()..nregs {
            st[r] = None;
            jump[r] = None;
        }
    }
    if i.class == Class::NewStruct && i.c() < nregs {
        st[i.c()] = Some(n);
    }
    jump
}

/// The fresh registers before each of `at` (indices in `plan.ins`).
pub(super) fn fresh(plan: &Plan, p: &Proto, at: &[usize]) -> HashMap<usize, Fresh> {
    let nregs = p.nregs as usize;
    let nb = plan.starts.len();
    let mut block_in: Vec<Option<Fresh>> = vec![None; nb];
    block_in[0] = Some(vec![None; nregs]);
    let mut work = vec![0usize];
    while let Some(bi) = work.pop() {
        let mut st = block_in[bi].clone().unwrap();
        let mut jump = st.clone();
        for n in plan.range(bi) {
            jump = step_fresh(&mut st, n, &plan.ins[n], p);
        }
        let (fall, target) = plan.succs(bi);
        for (s, out) in [(fall, &st), (target, &jump)] {
            let Some(s) = s else { continue };
            let new = match &block_in[s] {
                None => out.clone(),
                Some(old) => old.iter().zip(out).map(|(x, y)| if x == y { *x } else { None }).collect(),
            };
            if block_in[s].as_ref() != Some(&new) {
                block_in[s] = Some(new);
                work.push(s);
            }
        }
    }
    let mut out = HashMap::new();
    for &n in at {
        let bi = plan.starts.partition_point(|&s| s <= n) - 1;
        let Some(mut st) = block_in[bi].clone() else { continue };
        for k in plan.starts[bi]..n {
            step_fresh(&mut st, k, &plan.ins[k], p);
        }
        out.insert(n, st);
    }
    out
}

/// The class of the `NewStruct` `i` of `p`.
pub(super) fn class_of(i: &Ins, p: &Proto) -> *const Proto {
    tsundere_core::interp::jit::module_proto(p, p.code[i.pc + 1] as usize)
}

/// The field of `class`'s layout an access of `atom` needing `kind` (`vmj::FIELD_F64`,
/// `FIELD_I32`, `FIELD_READ`) reads or writes: its index, which is its inline slot.
fn layout_slot(class: *const Proto, atom: u32, kind: u32) -> Option<usize> {
    // SAFETY: a function of a loaded module, which lives as long as the code compiled from it.
    let fields = unsafe { &(*class).layout_fields };
    let j = fields.iter().position(|f| f.0 == atom)?;
    let ok = match kind {
        FIELD_F64 => fields[j].1 == Ty::F64,
        FIELD_I32 => fields[j].1 == Ty::I32,
        FIELD_READ => true,
        _ => false,
    };
    ok.then_some(j)
}

/// The field accesses of `plan` (of `p`) that the facts at its entry prove (see the header): by
/// pc, the access's receiver and its field at the layout's slot.
pub(super) fn known(plan: &Plan, p: &Proto, facts: &[Fact]) -> HashMap<usize, (usize, fields::Field)> {
    let nregs = p.nregs as usize;
    type St = Vec<Option<*const Proto>>;
    let mut entry: St = vec![None; nregs];
    for f in facts {
        if f.reg < nregs {
            entry[f.reg] = Some(f.class);
        }
    }
    // One instruction: what it proves, and the states on its edges.
    let step = |st: &mut St, i: &Ins| -> (St, Option<(usize, fields::Field)>) {
        let mut ud = use_def(i.w, p, nregs);
        if let Some(r) = key_reg(&p.code, i.pc) {
            ud.uses.add(r);
        }
        let proved = fields::site(i, p).and_then(|(r, f)| {
            let class = (*st.get(r)?)?;
            let j = layout_slot(class, f.atom, f.kind)?;
            Some((r, fields::Field { slot: j as u32, ..f }))
        });
        let mut jump = st.clone();
        for r in 0..nregs {
            let read = ud.uses.has(r) && proved.is_none_or(|(x, _)| x != r);
            if read || ud.def_fall.has(r) {
                st[r] = None;
            }
            if read || ud.def_jump.has(r) {
                jump[r] = None;
            }
        }
        if matches!(i.class, Class::Call | Class::New | Class::NewStruct | Class::CallI { .. }) {
            for r in i.a()..nregs {
                st[r] = None;
                jump[r] = None;
            }
        }
        (jump, proved)
    };
    let nb = plan.starts.len();
    let mut block_in: Vec<Option<St>> = vec![None; nb];
    block_in[0] = Some(entry);
    let mut work = vec![0usize];
    while let Some(bi) = work.pop() {
        let mut st = block_in[bi].clone().unwrap();
        let mut jump = st.clone();
        for n in plan.range(bi) {
            jump = step(&mut st, &plan.ins[n]).0;
        }
        let (fall, target) = plan.succs(bi);
        for (s, out) in [(fall, &st), (target, &jump)] {
            let Some(s) = s else { continue };
            let new = match &block_in[s] {
                None => out.clone(),
                Some(old) => old.iter().zip(out).map(|(x, y)| if x == y { *x } else { None }).collect(),
            };
            if block_in[s].as_ref() != Some(&new) {
                block_in[s] = Some(new);
                work.push(s);
            }
        }
    }
    let mut out = HashMap::new();
    for bi in 0..nb {
        let Some(mut st) = block_in[bi].clone() else { continue };
        for n in plan.range(bi) {
            let i = &plan.ins[n];
            if let (_, Some(at)) = step(&mut st, i) {
                out.insert(i.pc, at);
            }
        }
    }
    out
}

/// What a body's instruction that reads a parameter holding an instance not made does to it
/// (`removable`; codegen, `virtual_access`): the field, by its index in the class's layout.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Access {
    /// Read as the access reads it (its class says how).
    Read(usize),
    /// Written with the number R[B] (`SetFieldF` / `W`).
    Write(usize),
}

/// The access `i` (of `p`) makes of `reg`, holding an instance of `class`, when it is one a body
/// may make of an instance not made: a read of a field of the layout (as a typed field of its
/// kind, `GetFieldF` / `W` / `V`, `GetFieldNF` / `NW`, a declared field's read, a property's
/// read, a number property's read), or a typed store of a number into a field of its kind; the
/// register is no operand of it but its receiver.
pub fn access(i: &Ins, p: &Proto, reg: usize, class: *const Proto) -> Option<Access> {
    let atom = *p.code.get(i.pc + 1)?;
    let (recv, kind, write) = match i.class {
        Class::GetField(Kind::F) => (i.b(), FIELD_F64, false),
        Class::GetField(Kind::W) => (i.b(), FIELD_I32, false),
        Class::GetField(Kind::V) => (i.b(), FIELD_READ, false),
        Class::GetFieldNum { int } => (i.b(), if int { FIELD_I32 } else { FIELD_F64 }, false),
        Class::GetFieldD => (
            i.b(),
            match declared_field(p, i.pc) {
                Some(true) => FIELD_I32,
                Some(false) => FIELD_F64,
                None => FIELD_READ,
            },
            false,
        ),
        // A `length` the source declared (a guess: an int32) is not this one.
        Class::GetProp if !i.guess => (i.b(), FIELD_READ, false),
        Class::GetPropNum => (i.b(), FIELD_READ, false),
        Class::SetField(Kind::F) if i.b() != reg => (i.a(), FIELD_F64, true),
        Class::SetField(Kind::W) if i.b() != reg => (i.a(), FIELD_I32, true),
        _ => return None,
    };
    if recv != reg || (!write && i.a() == reg) {
        return None;
    }
    let j = layout_slot(class, atom, kind)?;
    Some(if write { Access::Write(j) } else { Access::Read(j) })
}

/// Whether an instance of `class` given to the body planned as `plan` (of `q`) in its register
/// `reg` need not be made (see the header): every instruction that reads the register is an
/// `access` of it or an exit, none writes it or holds it in a call's window, and no step may read
/// or write any register.
pub(super) fn removable(plan: &Plan, q: &Proto, reg: usize, class: *const Proto) -> bool {
    let nregs = q.nregs as usize;
    if reg >= nregs {
        return false;
    }
    plan.ins.iter().all(|i| {
        if i.class == Class::Exit {
            return true;
        }
        if i.class == Class::Step && effects_of(i.w, q).all {
            return false;
        }
        if matches!(i.class, Class::Call | Class::New | Class::NewStruct | Class::CallI { .. }) && i.a() <= reg {
            return false;
        }
        let mut ud = use_def(i.w, q, nregs);
        if let Some(r) = key_reg(&q.code, i.pc) {
            ud.uses.add(r);
        }
        if ud.def_fall.has(reg) || ud.def_jump.has(reg) {
            return false;
        }
        !ud.uses.has(reg) || access(i, q, reg, class).is_some()
    })
}

/// Whether instances of `class` may be left unmade: a layout of numbers alone (no reference to
/// count, nothing to make dense), of at most `NEW_STRUCT_FIELDS` fields.
pub(super) fn numbers_only(class: *const Proto) -> bool {
    // SAFETY: as in `layout_slot`.
    let fields = unsafe { &(*class).layout_fields };
    !fields.is_empty() && fields.len() <= tsundere_core::interp::NEW_STRUCT_FIELDS && fields.iter().all(|f| matches!(f.1, Ty::F64 | Ty::I32))
}
