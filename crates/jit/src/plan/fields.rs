//! Field groups: the typed field accesses of one value that one proof serves.
//!
//! A typed field access (`GetFieldF` / `W`, `SetFieldF` / `W`, `GetFieldNF` / `NW`) is guarded by
//! its receiver's shape, compared with the instruction's own cache. `a.x * b.x + a.y * b.y +
//! a.z * b.z` so tested two values six times, each test two loads, a compare and a branch. Here the
//! accesses of one value are a **group**: the first one compiled code reaches (the *lead*) proves
//! that the value is an object whose shape holds every field the group reads or writes
//! (`vmj::prove_fields`, cached in the group: one compare), and the others (*followers*) read or
//! write their slot with no test.
//!
//! A follower is an access that every path reaches through an access of the same value (the same
//! register with no write between, or a `Move` of it) with no instruction between that may run the
//! program's code: an object keeps its shape until a property is added or deleted, it is frozen, a
//! field is made read-only or an accessor, or its prototype changes (`structs.rs`), which only
//! code can do. What may not run code
//! is listed (`quiet`); everything else ends every group.
//!
//! The lead's proof has no slow path: a value that fails it is not the instance the source
//! declared (or one that left its class's layout: docs/language.md, "Typed fields"), and compiled
//! code leaves there, as it does at the miss of a guarded read (`cold`); the interpreter runs the
//! access as written. So what follows a lead is proved on every path. A group of one access keeps
//! the code it had (its own cache, its handler), but a converting read (`GetFieldNF` / `NW`),
//! whose handler may run a getter: it is a lead of its own group, so that it is quiet too.
//!
//! **Slots.** An access's slot is proved at run time (`interp/fields.rs`: C is the slot its cache
//! was proved for, the compiler's guess before), so a group fixes each field's slot when it is
//! compiled: the C of an access of that field whose cache is filled (the interpreter found it
//! there), else the compiler's. The proof is of those slots (`structs::is_field`), so a value
//! whose field is elsewhere fails it, and every access of the group reads the field at the one
//! slot. A lone access reads C as its cache has it, at run time.

use super::*;

/// What a typed field access is to its group, with the slot it reads or writes there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pooled {
    /// It proves the group (`Plan::groups`' index) and leaves when the proof fails.
    Lead(usize, u32),
    /// Every path to it passed its group's lead: no test.
    Follow(u32),
}

impl Pooled {
    /// The slot the access reads or writes.
    pub fn slot(self) -> u32 {
        match self {
            Pooled::Lead(_, s) | Pooled::Follow(s) => s,
        }
    }
}

/// A field of a group: its slot, its name's atom, whether it is an `I32` slot.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Field {
    pub slot: u32,
    pub atom: u32,
    pub int: bool,
}

/// The register a typed field access reads its receiver from, and the field, when `i` is one.
fn site(i: &Ins, p: &Proto) -> Option<(usize, Field)> {
    let (r, int) = match i.class {
        Class::GetField(Kind::F) => (i.b(), false),
        Class::GetField(Kind::W) => (i.b(), true),
        Class::SetField(Kind::F) => (i.a(), false),
        Class::SetField(Kind::W) => (i.a(), true),
        Class::GetFieldNum { int } => (i.b(), int),
        _ => return None,
    };
    let atom = *p.code.get(i.pc + 1)?;
    Some((r, Field { slot: i.c() as u32, atom, int }))
}

/// Whether the access's C is a slot the interpreter proved (its cache holds a shape), not the
/// compiler's guess.
fn proved(i: &Ins, p: &Proto) -> bool {
    p.code.get(i.pc + 2..i.pc + 4).is_some_and(|w| w.iter().any(|x| *x != 0))
}

/// Whether the instruction runs no code of the program on any of its paths, the VM's included (a
/// getter, a `valueOf`, a proxy's trap, a callee): only these keep a group going.
fn quiet(class: Class) -> bool {
    matches!(
        class,
        Class::F(..)
            | Class::W(..)
            | Class::WToF
            | Class::JF(_)
            | Class::JW(_)
            | Class::Jmp
            | Class::Move
            | Class::LoadI
            | Class::LoadK
            | Class::LoadKRef
            | Class::LoadPrim
            | Class::Truthy { .. }
            | Class::Nil { .. }
            | Class::TypeIs { .. }
            | Class::GetField(_)
            | Class::SetField(_)
            | Class::GetFieldNum { .. }
            | Class::GetDense(_)
            | Class::GetTyped(_)
            | Class::SetDense(_)
            | Class::SetTyped(_)
            | Class::LenW
    )
}

/// The access (an index in `plan.ins`) every path to here passed last for each register's value,
/// with nothing but quiet instructions since; `None`: no such access.
type Last = Vec<Option<usize>>;

fn join(a: &Last, b: &Last) -> Last {
    a.iter().zip(b).map(|(x, y)| if x == y { *x } else { None }).collect()
}

/// One instruction: the state after it on its fall-through edge and on its jump edge, and what
/// the access `n` found for its receiver before it (`found`).
fn transfer(st: &mut Last, n: usize, i: &Ins, p: &Proto, found: &mut Option<Option<usize>>) -> Last {
    let nregs = st.len();
    if !quiet(i.class) {
        st.fill(None);
        return st.clone();
    }
    let mut jump = st.clone();
    if let Some((r, _)) = site(i, p) {
        if r >= nregs {
            st.fill(None);
            return st.clone();
        }
        *found = Some(st[r]);
        st[r] = Some(n);
        // The jump edge is the miss: nothing is known of the value there.
        jump[r] = None;
    }
    if i.class == Class::Move && i.a() < nregs && i.b() < nregs {
        let v = st[i.b()];
        st[i.a()] = v;
        jump[i.a()] = v;
        return jump;
    }
    let ud = use_def(i.w, p, nregs);
    for r in 0..nregs {
        if ud.def_fall.has(r) || ud.def_jump.has(r) {
            st[r] = None;
            jump[r] = None;
        }
    }
    jump
}

/// The groups of `plan`'s typed field accesses: what each pooled access is, by pc, and each
/// group's fields.
pub(super) fn field_groups(plan: &Plan, p: &Proto) -> (HashMap<usize, Pooled>, Vec<Vec<Field>>) {
    let none = (HashMap::new(), Vec::new());
    if std::env::var_os("TSUN_DERE_GROUPS").is_some_and(|v| v == "0") || !plan.ins.iter().any(|i| site(i, p).is_some()) {
        return none;
    }
    let nregs = p.nregs as usize;
    let nb = plan.starts.len();
    let mut block_in: Vec<Option<Last>> = vec![None; nb];
    block_in[0] = Some(vec![None; nregs]);
    let mut work = vec![0usize];
    while let Some(bi) = work.pop() {
        let mut st = block_in[bi].clone().unwrap();
        let mut jump = st.clone();
        for n in plan.range(bi) {
            jump = transfer(&mut st, n, &plan.ins[n], p, &mut None);
        }
        let (fall, target) = plan.succs(bi);
        for (s, out) in [(fall, &st), (target, &jump)] {
            let Some(s) = s else { continue };
            let new = match &block_in[s] {
                None => out.clone(),
                Some(old) => join(old, out),
            };
            if block_in[s].as_ref() != Some(&new) {
                block_in[s] = Some(new);
                work.push(s);
            }
        }
    }
    // Each access's lead: itself, or the lead of the access before it; each lead's accesses.
    let mut lead: HashMap<usize, usize> = HashMap::new();
    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut order: Vec<usize> = Vec::new();
    for bi in 0..nb {
        let Some(mut st) = block_in[bi].clone() else { continue };
        for n in plan.range(bi) {
            let i = &plan.ins[n];
            let mut found = None;
            transfer(&mut st, n, i, p, &mut found);
            let (Some(before), Some(_)) = (found, site(i, p)) else { continue };
            // The access before it is in an earlier block or earlier in this one, but a loop's
            // back edge may name one not seen yet: such an access leads.
            let l = before.and_then(|m| lead.get(&m).copied()).unwrap_or(n);
            if l == n {
                order.push(n);
            }
            lead.insert(n, l);
            members.entry(l).or_default().push(n);
        }
    }
    // A follower whose access before it was not seen when it was met was made a lead, and what
    // then followed it joined its group: sound (it proves what it and they read), only a test more.
    let mut pooled = HashMap::new();
    let mut groups = Vec::new();
    for l in order {
        let ms = members.remove(&l).unwrap_or_default();
        // A lone guarded access keeps its own code; a lone converting read is a lead (see above).
        if ms.len() == 1 && !matches!(plan.ins[l].class, Class::GetFieldNum { .. }) {
            continue;
        }
        // Each field once, at the slot an access of it proved, else at the compiler's (see
        // "Slots" above).
        let mut fs: Vec<(Field, bool)> = Vec::new();
        for &n in &ms {
            let i = &plan.ins[n];
            let Some((_, f)) = site(i, p) else { continue };
            let known = proved(i, p);
            match fs.iter_mut().find(|(e, _)| e.atom == f.atom && e.int == f.int) {
                Some((e, was)) if known && !*was => (*e, *was) = (f, true),
                Some(_) => {}
                None => fs.push((f, known)),
            }
        }
        let slot = |n: usize| -> u32 {
            let (_, f) = site(&plan.ins[n], p).expect("a typed field access");
            fs.iter().find(|(e, _)| e.atom == f.atom && e.int == f.int).map_or(f.slot, |(e, _)| e.slot)
        };
        for &n in &ms {
            let at = plan.ins[n].pc;
            pooled.insert(at, if n == l { Pooled::Lead(groups.len(), slot(n)) } else { Pooled::Follow(slot(n)) });
        }
        groups.push(fs.into_iter().map(|(f, _)| f).collect());
    }
    (pooled, groups)
}
