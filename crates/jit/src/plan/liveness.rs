//! Register sets, what an instruction reads and writes, and liveness over the whole function.

use super::*;

/// A set of registers (a frame has at most 256).
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Regs([u64; 4]);

impl Regs {
    pub fn has(&self, r: usize) -> bool {
        r < 256 && self.0[r / 64] & (1 << (r % 64)) != 0
    }
    pub(super) fn add(&mut self, r: usize) {
        if r < 256 {
            self.0[r / 64] |= 1 << (r % 64);
        }
    }
    pub(super) fn remove(&mut self, r: usize) {
        if r < 256 {
            self.0[r / 64] &= !(1 << (r % 64));
        }
    }
    pub(super) fn union(&mut self, o: &Regs) {
        for k in 0..4 {
            self.0[k] |= o.0[k];
        }
    }
    pub(super) fn all(n: usize) -> Regs {
        let mut r = Regs::default();
        for i in 0..n {
            r.add(i);
        }
        r
    }
}

/// What an instruction reads, and what it writes on its fall-through edge and on its jump edge
/// (an instruction that writes only on one edge, a guarded read, writes nothing on the other).
pub(super) struct UseDef {
    pub(super) uses: Regs,
    pub(super) def_fall: Regs,
    pub(super) def_jump: Regs,
}

pub(super) fn use_def(w: u32, p: &Proto, nregs: usize) -> UseDef {
    let (a, b, c) = (opcode::a(w), opcode::b(w), opcode::c(w));
    let set = |rs: &[usize]| {
        let mut s = Regs::default();
        for &r in rs {
            s.add(r);
        }
        s
    };
    let both = |uses: &[usize], defs: &[usize]| UseDef { uses: set(uses), def_fall: set(defs), def_jump: set(defs) };
    let fall_only = |uses: &[usize], defs: &[usize]| UseDef { uses: set(uses), def_fall: set(defs), def_jump: Regs::default() };
    let window = |n: usize| {
        let mut v = vec![a];
        v.extend(a + 3..a + 4 + n);
        v
    };
    match classify(w, p) {
        Class::F(_, rhs) | Class::W(_, rhs) => both(&if rhs == Rhs::Reg { vec![b, c] } else { vec![b] }, &[a]),
        Class::WToF | Class::ToF64 | Class::ToI32 | Class::Move | Class::GetCell | Class::GetProp | Class::LenW => match classify(w, p) {
            Class::LenW => fall_only(&[b], &[a]),
            _ => both(&[b], &[a]),
        },
        Class::JF(j) | Class::JW(j) => both(&if j.k { vec![a] } else { vec![a, b] }, &[]),
        Class::LoadI | Class::LoadK | Class::LoadKRef | Class::LoadPrim | Class::GetMod | Class::GetUp | Class::GetGlobal => both(&[], &[a]),
        Class::SetMod | Class::SetUp | Class::Truthy { .. } | Class::Nil { .. } | Class::TypeIs { .. } => both(&[a], &[]),
        Class::SetCell | Class::SetProp => both(&[a, b], &[]),
        Class::Eq { k, .. } => both(&if k { vec![a] } else { vec![a, b] }, &[]),
        Class::NewEnd => both(&[a, c], &[a, c]),
        Class::GetField(_) => fall_only(&[b], &[a]),
        Class::SetField(_) => both(&[a, b], &[]),
        Class::GetDense(_) | Class::GetTyped(_) => fall_only(&[b, c], &[a]),
        Class::SetDense(_) | Class::SetTyped(_) | Class::SetElem | Class::SetNum { .. } => both(&[a, b, c], &[]),
        Class::GetNum { imm, .. } | Class::GetElem { imm } | Class::GetElemField { imm } => both(&if imm { vec![b] } else { vec![b, c] }, &[a]),
        Class::GetFieldNum { .. } | Class::GetPropNum | Class::GetFieldD => both(&[b], &[a]),
        Class::SetFieldD => both(&[a, b], &[]),
        Class::GetNums | Class::GetElems => both(&[b], &(a..a + (c >> 4) + 1).collect::<Vec<_>>()),
        Class::Arith(_, rhs) => both(&if rhs == Rhs::Reg { vec![b, c] } else { vec![b] }, &[a]),
        Class::Neg => both(&[b], &[a]),
        Class::NewArr | Class::NewObj => {
            let mut defs: Vec<usize> = (b..b + c).collect();
            defs.push(a);
            both(&(b..b + c).collect::<Vec<_>>(), &defs)
        }
        Class::ToDense => both(&[a], &[]),
        Class::NewTarget | Class::NewArrK => both(&[], &[a]),
        Class::TypeOf => both(&[b], &[a]),
        Class::LooseEq { .. } => both(&[a, b], &[]),
        Class::Cmp(j) => both(&if j.k { vec![a] } else { vec![a, b] }, &[]),
        // `CallT` writes its callee and `this` itself.
        Class::Call if opcode::op_of(w) == Op::CallT => both(&(a + 4..a + 4 + call_args(w, p)).collect::<Vec<_>>(), &[a]),
        Class::CallI { n, .. } => both(&(a + 4..a + 4 + n as usize).collect::<Vec<_>>(), &[a]),
        Class::Call => both(&window(b), &[a]),
        Class::New => both(&window(b), &[a, c]),
        Class::NewStruct => {
            let mut uses = vec![a];
            uses.extend(a + 4..a + 4 + b);
            fall_only(&uses, &[c])
        }
        Class::Ret => both(&[a], &[]),
        Class::GuardFn => both(&[a], &[]),
        Class::Jmp | Class::RetUndef => both(&[], &[]),
        Class::StrCode => UseDef { uses: set(&[a + 3, a + 4]), def_fall: Regs::default(), def_jump: set(&[a]) },
        Class::MathN => {
            let n = tsundere_core::interp::MATH_FNS[opcode::c(w)].1 as usize;
            UseDef { uses: set(&(b..b + n).collect::<Vec<_>>()), def_fall: Regs::default(), def_jump: set(&[a]) }
        }
        Class::MathF => UseDef { uses: set(&(a + 4..a + 4 + b).collect::<Vec<_>>()), def_fall: Regs::default(), def_jump: set(&[a]) },
        Class::Step => {
            let e = effects_of(w, p);
            if e.all {
                UseDef { uses: Regs::all(nregs), def_fall: Regs::default(), def_jump: Regs::default() }
            } else if jump_target_of(w) {
                fall_only(&e.reads, &[])
            } else {
                both(&e.reads, &e.writes)
            }
        }
        // What leaves may be followed by anything the interpreter does.
        Class::Exit => UseDef { uses: Regs::all(nregs), def_fall: Regs::default(), def_jump: Regs::default() },
    }
}

/// The register the instruction at `pc` reads its property key from, when its key word names one
/// (`DefProp` with a computed key; the other opcodes with such a word read any register to the
/// plan): `effects` and `use_def`, which see the instruction's word alone, do not list it.
pub fn key_reg(code: &[u32], pc: usize) -> Option<usize> {
    let op = opcode::op_of(opcode::generic(code[pc]));
    let key = *code.get(pc + 1)?;
    (opcode::form(op).aux == Aux::Key && key & tsundere_core::interp::SUPER_KEY_REG != 0).then_some((key & 0xff) as usize)
}

/// The opcode of `w` has a jump edge.
pub(super) fn jump_target_of(w: u32) -> bool {
    let op = opcode::op_of(w);
    op == Op::Jmp || opcode::form(op).aux == Aux::Jump || opcode::form(op).aux.has_miss()
}

/// The registers live before each instruction of the function (every instruction, not only the
/// ones compiled code runs: after an exit the interpreter runs the rest), by pc. A register is
/// live where some path from there reads it before writing it; an instruction inside a `try`
/// may go to its handler, which writes the exception's register. An instruction the rules do not
/// know reads every register.
pub fn liveness(p: &Proto) -> Result<HashMap<usize, Regs>, String> {
    let code = &p.code;
    let nregs = p.nregs as usize;
    let mut pcs = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        pcs.push(pc);
        pc += opcode::len(opcode::op_of(code[pc]));
    }
    let info: Vec<(UseDef, Option<usize>, Option<usize>)> = pcs
        .iter()
        .map(|&pc| {
            let w = opcode::generic(code[pc]);
            let op = opcode::op_of(w);
            let mut ud = use_def(w, p, nregs);
            // A computed key's register, which the instruction's word does not name.
            if let Some(r) = key_reg(code, pc) {
                ud.uses.add(r);
            }
            let class = classify(w, p);
            let ends = matches!(class, Class::Jmp | Class::Ret | Class::RetUndef) || matches!(op, Op::Throw | Op::Halt);
            let fall = (!ends).then(|| pc + opcode::len(op));
            let jump = jump_target(code, pc, op).ok().flatten();
            (ud, fall, jump)
        })
        .collect();
    let mut live: HashMap<usize, Regs> = pcs.iter().map(|&pc| (pc, Regs::default())).collect();
    loop {
        let mut changed = false;
        for (n, &pc) in pcs.iter().enumerate().rev() {
            let (ud, fall, jump) = &info[n];
            let mut out = ud.uses;
            let edge = |to: Option<usize>, defs: &Regs, out: &mut Regs| {
                if let Some(to) = to
                    && let Some(l) = live.get(&to)
                {
                    let mut l = *l;
                    for k in 0..4 {
                        l.0[k] &= !defs.0[k];
                    }
                    out.union(&l);
                }
            };
            edge(*fall, &ud.def_fall, &mut out);
            edge(*jump, &ud.def_jump, &mut out);
            for h in p.handlers.iter().filter(|h| (h.start as usize) <= pc && pc < h.end as usize) {
                let mut l = live.get(&(h.target as usize)).copied().unwrap_or_default();
                l.remove(h.reg as usize);
                out.union(&l);
            }
            if live[&pc] != out {
                live.insert(pc, out);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    Ok(live)
}

/// Whether any instruction of `p` may read `this` (R[0]): one that reads it, or one that may read
/// any register (a step the rules do not list, an exit: the interpreter after it). A direct call of
/// a function that cannot leaves the slot as it is (`codegen`, `direct`).
pub fn reads_this(p: &Proto) -> bool {
    let nregs = p.nregs as usize;
    let mut pc = 0;
    while pc < p.code.len() {
        let w = opcode::generic(p.code[pc]);
        if use_def(w, p, nregs).uses.has(0) {
            return true;
        }
        pc += opcode::len(opcode::op_of(w));
    }
    false
}
