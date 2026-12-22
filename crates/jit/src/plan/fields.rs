//! Field groups: the typed field accesses of one value that one proof serves.
//!
//! A typed field access (`GetFieldF` / `W`, `SetFieldF` / `W`, `GetFieldNF` / `NW`) is guarded by
//! its receiver's shape, compared with the instruction's own cache. So is a declared field's read
//! or write of any kind (`GetFieldD`, `SetFieldD`: an object's, a string's, a number's field of a
//! class, read or written as a value), which is an access of the same kind here: its group proves
//! the field an own data property in its slot (writable and of no number kind for a write).
//! `a.x * b.x + a.y * b.y + a.z * b.z` so tested two values six times, each test two loads, a
//! compare and a branch. Here the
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
    /// Every path to it passed its group's lead (the group's index): no test.
    Follow(usize, u32),
}

impl Pooled {
    /// The slot the access reads or writes.
    pub fn slot(self) -> u32 {
        match self {
            Pooled::Lead(_, s) | Pooled::Follow(_, s) => s,
        }
    }
}

/// A field of a group: its slot, its name's atom, and what its accesses need of the slot
/// (`vmj::FIELD_F64`, `FIELD_I32`, `FIELD_READ`, `FIELD_WRITE`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Field {
    pub slot: u32,
    pub atom: u32,
    pub kind: u32,
}

thread_local! {
    /// The accesses the facts at a body's entry prove (`scalar::known`), while its groups are
    /// made: no group's, as if they were no field accesses.
    static PROVED: std::cell::RefCell<std::collections::HashSet<usize>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

/// The register a field access reads its receiver from, and the field, when `i` is one.
pub(super) fn site(i: &Ins, p: &Proto) -> Option<(usize, Field)> {
    use tsundere_core::interp::jit::{FIELD_F64, FIELD_I32, FIELD_READ, FIELD_WRITE};
    if PROVED.with(|k| k.borrow().contains(&i.pc)) {
        return None;
    }
    // A guess given up (`generic`), or a guarded read the interpreter saw miss (`missed`: its
    // values are not all of the layout, an array of an interface's objects filled with ordinary
    // literals): the access is its own, with its own cache and slow path, where a group's lead
    // would leave compiled code at every such value.
    if generic(i.pc) || i.either || missed(i.class, &p.code, i.pc) {
        return None;
    }
    let (r, kind) = match i.class {
        Class::GetField(Kind::F) => (i.b(), FIELD_F64),
        Class::GetField(Kind::W) => (i.b(), FIELD_I32),
        Class::SetField(Kind::F) => (i.a(), FIELD_F64),
        Class::SetField(Kind::W) => (i.a(), FIELD_I32),
        Class::GetFieldNum { int } => (i.b(), if int { FIELD_I32 } else { FIELD_F64 }),
        // A field declared `f64` / `i32` (`declared_field`): proved a number's slot of its kind,
        // and read as the number.
        Class::GetFieldD => (
            i.b(),
            match declared_field(p, i.pc) {
                Some(true) => FIELD_I32,
                Some(false) => FIELD_F64,
                None => FIELD_READ,
            },
        ),
        Class::SetFieldD => (i.a(), FIELD_WRITE),
        // A property with no declaration that its site's cache found an own inline slot of (the
        // interpreter ran it: `GetPropOwn`, `SetPropOwn`): the same access, proved the same way.
        // The slot is the cache's; a value of another shape with the property there passes too.
        Class::GetProp if own_site(i, p, Op::GetPropOwn) => (i.b(), FIELD_READ),
        Class::SetProp if own_site(i, p, Op::SetPropOwn) => (i.a(), FIELD_WRITE),
        // A store whose site's cache found a number's slot of a typed layout (`SetPropNum`: a
        // typed value written to a typed field, which the compiler leaves a property's write):
        // the store of a typed field, proved as `SetFieldF` / `W`'s is.
        Class::SetProp if num_store(i, p).is_some() => (i.a(), if num_store(i, p) == Some(true) { FIELD_I32 } else { FIELD_F64 }),
        _ => return None,
    };
    let atom = *p.code.get(i.pc + 1)?;
    Some((r, Field { slot: i.c() as u32, atom, kind }))
}

/// Whether the property instruction `i` is in the cached form `form` now (its site ran, and found
/// an own inline slot), while compiled code is made of guesses (`guessing`).
fn own_site(i: &Ins, p: &Proto, form: Op) -> bool {
    guessing() && p.code.get(i.pc).is_some_and(|w| opcode::decode(*w & 0xff) == Some(form))
}

/// Whether the property write `i` is in the cached form of a typed field's store now
/// (`SetPropNum`: its site ran, and found a number's slot of a typed layout), while compiled code
/// is made of guesses; and whether the slot is an `I32` one (the site's last word: 0 `F64`, 1
/// `I32`).
pub fn num_store(i: &Ins, p: &Proto) -> Option<bool> {
    if i.class != Class::SetProp || !own_site(i, p, Op::SetPropNum) {
        return None;
    }
    Some(*p.code.get(i.pc + opcode::len(Op::SetProp) - 1)? != 0)
}

/// The field an element's typed field read (`GetElemFN` of an `F64` or `I32` field) reads, when it
/// leads a group of its own: its receiver is in no register, so it is alone in it, and it is a
/// lead (its handler may run the program's code: a getter, a proxy's trap, a conversion), whose
/// proof is of the element and whose exit is also where the array or the index is another. Its
/// slot is its last word's low byte (the cache's, else the compiler's guess), its kind the
/// word's. A property declared `number` (`ELEM_FIELD_PROP`) is no layout's field: none.
fn elem_site(i: &Ins, p: &Proto) -> Option<Field> {
    use tsundere_core::interp::jit::{FIELD_F64, FIELD_I32};
    if !matches!(i.class, Class::GetElemField { .. }) || generic(i.pc) || i.either {
        return None;
    }
    let (atom, w) = (*p.code.get(i.pc + 1)?, *p.code.get(i.pc + 4)?);
    if w & tsundere_core::interp::ELEM_FIELD_PROP != 0 {
        return None;
    }
    let kind = if w & tsundere_core::interp::ELEM_FIELD_I32 != 0 { FIELD_I32 } else { FIELD_F64 };
    Some(Field { slot: w & 0xff, atom, kind })
}

/// Whether an access is a lead of its group even when it is alone in it: one whose handler may run
/// the program's code (a converting read, a declared field's, a property's), which a group's proof
/// makes quiet.
fn leads_alone(class: Class) -> bool {
    matches!(class, Class::GetFieldNum { .. } | Class::GetFieldD | Class::SetFieldD | Class::GetProp | Class::SetProp)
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
            // `===` and `typeof` convert nothing; a module slot, a captured variable or a cell is a
            // load or a store (a store releases what it replaces, as a `Move` does).
            | Class::Eq { .. }
            | Class::TypeOf
            | Class::GetMod
            | Class::SetMod
            | Class::GetUp
            | Class::SetUp
            | Class::GetCell
            | Class::SetCell
            | Class::GetField(_)
            | Class::SetField(_)
            | Class::GetFieldNum { .. }
            // Pooled whenever groups are made (`leads_alone`): a proof or an exit, no code run.
            | Class::GetFieldD
            | Class::SetFieldD
            | Class::GetDense(_)
            | Class::GetTyped(_)
            | Class::SetDense(_)
            | Class::SetTyped(_)
            | Class::LenW
            // An inlined method's guard compares its callee and jumps.
            | Class::GuardFn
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
    // A property's access in a group (`site`) is a proof or an exit: quiet as a declared field's;
    // one a fact proves is a load or a store.
    let proved = PROVED.with(|k| k.borrow().contains(&i.pc));
    if !proved && !quiet(i.class) && site(i, p).is_none() && elem_site(i, p).is_none() {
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
///
/// The accesses a body's facts prove (`scalar::known`: of an instance its caller made) are in a
/// group of their own, with no lead: each reads or writes the layout's slot with no test, and
/// takes part in no other group (another's lead proves nothing of a slot of theirs).
pub(super) fn field_groups(plan: &Plan, p: &Proto) -> (HashMap<usize, Pooled>, Vec<Vec<Field>>) {
    let none = (HashMap::new(), Vec::new());
    if std::env::var_os("TSUN_DERE_GROUPS").is_some_and(|v| v == "0") {
        return none;
    }
    let facts = scalar::FACTS.with(|f| f.borrow().clone());
    let known = if facts.is_empty() { HashMap::new() } else { scalar::known(plan, p, &facts) };
    PROVED.with(|k| *k.borrow_mut() = known.keys().copied().collect());
    let (mut pooled, mut groups) = made_groups(plan, p);
    PROVED.with(|k| k.borrow_mut().clear());
    if !known.is_empty() {
        let mut fs: Vec<Field> = Vec::new();
        let mut pcs: Vec<(&usize, &(usize, Field))> = known.iter().collect();
        pcs.sort_by_key(|(pc, _)| **pc);
        for (&pc, &(_, f)) in pcs {
            if !fs.contains(&f) {
                fs.push(f);
            }
            pooled.insert(pc, Pooled::Follow(groups.len(), f.slot));
        }
        groups.push(fs);
    }
    (pooled, groups)
}

/// `field_groups` of the accesses no fact proves.
fn made_groups(plan: &Plan, p: &Proto) -> (HashMap<usize, Pooled>, Vec<Vec<Field>>) {
    let none = (HashMap::new(), Vec::new());
    if !plan.ins.iter().any(|i| site(i, p).is_some() || elem_site(i, p).is_some()) {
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
        // A lone guarded access keeps its own code; a lone converting read or declared field's
        // access is a lead (see above).
        if ms.len() == 1 && !leads_alone(plan.ins[l].class) {
            continue;
        }
        // Each name at one slot, the one an access of it proved, else the compiler's (see "Slots"
        // above), whatever its accesses' kinds (a typed read and a value read of one field); then
        // each field once, by its name and what its accesses need.
        let mut slots: Vec<(u32, u32, bool)> = Vec::new();
        for &n in &ms {
            let i = &plan.ins[n];
            let Some((_, f)) = site(i, p) else { continue };
            let known = proved(i, p);
            match slots.iter_mut().find(|(atom, _, _)| *atom == f.atom) {
                Some((_, s, was)) if known && !*was => (*s, *was) = (f.slot, true),
                Some(_) => {}
                None => slots.push((f.atom, f.slot, known)),
            }
        }
        let slot = |n: usize| -> u32 {
            let (_, f) = site(&plan.ins[n], p).expect("a field access");
            slots.iter().find(|(atom, _, _)| *atom == f.atom).map_or(f.slot, |(_, s, _)| *s)
        };
        let mut fs: Vec<Field> = Vec::new();
        for &n in &ms {
            let Some((_, f)) = site(&plan.ins[n], p) else { continue };
            let f = Field { slot: slot(n), ..f };
            if !fs.contains(&f) {
                fs.push(f);
            }
        }
        for &n in &ms {
            let at = plan.ins[n].pc;
            pooled.insert(at, if n == l { Pooled::Lead(groups.len(), slot(n)) } else { Pooled::Follow(groups.len(), slot(n)) });
        }
        groups.push(fs);
    }
    for i in &plan.ins {
        if let Some(f) = elem_site(i, p) {
            pooled.insert(i.pc, Pooled::Lead(groups.len(), f.slot));
            groups.push(vec![f]);
        }
    }
    (pooled, groups)
}
