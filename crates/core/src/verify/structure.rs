//! The structure of one function, every instruction of it, reachable or not: the header's
//! numbers, the constants and array templates, the instruction stream decoded from word 0 with each operand field
//! checked against its kind (`opcode::Form`), the AUX words (atoms, keys, the literal shapes,
//! the inline caches in their state at load), the jump targets and the handler table. What an
//! instruction does to the registers is `flow.rs`'s, which runs on what this pass accepted.
//!
//! Every instruction is checked, not only the reachable ones: the VM itself walks a function's
//! code from word 0 when it loads it (`Proto::literals_in_realm`, which follows each `NewObj`'s
//! shape) and when shapes are freed (`Vm::forget_shapes`).

use super::{Fail, ModuleInfo, fail};
use crate::func::{ASYNC, CLASS, CTOR, DERIVED, FORWARD, GENERATOR, NEW_TARGET};
use crate::interp::SUPER_KEY_REG;
use crate::opcode::{self, Aux, Field, Layout, Op};
use crate::value::Value;
use crate::vm::Proto;

/// What `flow.rs` needs of the decoded function.
pub(super) struct Decoded {
    /// The opcode of the instruction that starts at each word; `None` for an AUX word.
    pub(super) ops: Vec<Option<Op>>,
    /// The first handler that covers the instruction at each word, plus one (0: none); empty
    /// when the function has no handlers.
    pub(super) handler: Vec<u32>,
}

/// The constants a function may have: numbers, the four primitives `LoadPrim` makes, strings,
/// BigInts.
/// Nothing a program could not write as a literal: no object, cell, symbol, raw pointer, and none
/// of the VM's own patterns (`EXCEPTION`, a hole). A NaN is one of the two the VM makes
/// (`Value::number`'s and the hardware's default): a positive NaN with a payload is a double, but
/// `-x` flips its sign bit (`op_neg`, `Value::double`), which makes it a tagged pointer.
pub(super) fn valid_constant(v: Value) -> bool {
    let canonical = |v: Value| !v.as_double().is_nan() || v.0 == f64::NAN.to_bits() || v.0 == crate::value::DEFAULT_NAN;
    (v.is_double() && canonical(v)) || v.is_int() || v.is_string() || v.is_bigint() || (v.0 >> 48 == 0xFFFC && v.0 & 0xFFFF_FFFF_FFFF <= 3)
}

/// The values an array template may hold: a constant's, but no string or BigInt (`NewArrK`
/// copies them without a count).
pub(super) fn valid_element(v: Value) -> bool {
    valid_constant(v) && !v.is_heap()
}

/// The opcodes no function's code may hold: `Halt` and the two accessor returns belong to the
/// VM's own code (a pseudo-frame's, `ACCESSOR_RET`), and the cached forms of a property
/// instruction are made by the interpreter from the generic one, whose cache it fills: at load
/// a cache must be empty, since the cached forms trust it. `CallH` is the interpreter's form of a
/// `Call` or `CallM` site that calls host functions (`interp/calls.rs`); it trusts nothing, but
/// what the site was is the interpreter's to say (and C of those two is 0 at load: `CALL_POLY`
/// is the interpreter's mark, a `No` field here).
fn not_at_load(op: Op) -> bool {
    use Op::*;
    matches!(
        op,
        Halt | GetterEnd
            | SetterEnd
            | CallH
            | GetPropOwn
            | GetPropProto
            | GetPropExtra
            | GetArrLen
            | GetPropGetter
            | GetPropPoly
            | SetPropOwn
            | SetPropExtra
            | SetPropAdd
            | SetPropSetter
            | SetPropPoly
            | SetPropNum
    )
}

/// The jump target of the instruction `i` at `pc`, if it jumps (`None`: it does not; the
/// target may be out of the code, which the caller checks).
pub(super) fn jump_target(op: Op, code: &[u32], pc: usize) -> Option<i64> {
    let form = opcode::form(op);
    if form.layout == Layout::J {
        return Some(pc as i64 + 1 + opcode::sj(code[pc]) as i64);
    }
    if form.aux == Aux::Jump {
        return Some(pc as i64 + 2 + code[pc + 1] as i32 as i64);
    }
    // A struct field's miss, `NewStruct`'s, an inlined body's guard's: the last word, from the
    // next instruction.
    if form.aux.has_miss() {
        let len = opcode::len(op);
        return Some((pc + len) as i64 + opcode::miss_offset(code[pc + len - 1]) as i64);
    }
    None
}

pub(super) fn decode(m: &ModuleInfo, p: &Proto) -> Result<Decoded, Fail> {
    header(m, p)?;
    for (i, v) in p.k.iter().enumerate() {
        if !valid_constant(*v) {
            return Err(fail(None, format!("constant {i} is not a number, a primitive, a string or a BigInt ({v:?})")));
        }
    }
    for (t, values) in p.arrays.iter().enumerate() {
        // `new_array` takes fewer than 2^32 - 1 values.
        if values.len() >= u32::MAX as usize {
            return Err(fail(None, format!("array template {t} has {} values, past an array's length", values.len())));
        }
        if let Some(j) = values.iter().position(|v| !valid_element(*v)) {
            return Err(fail(None, format!("array template {t}'s value {j} is not a number or a primitive ({:?})", values[j])));
        }
    }
    let code = &p.code;
    let n = code.len();
    let mut ops: Vec<Option<Op>> = vec![None; n];
    let mut pc = 0;
    while pc < n {
        let i = code[pc];
        let Some(op) = opcode::decode(i) else {
            return Err(fail(Some(pc), format!("{:#04x} is no opcode", i as u8)));
        };
        if not_at_load(op) {
            return Err(fail(Some(pc), format!("{op:?} is the VM's own: it is never in a function's code at load")));
        }
        let len = opcode::len(op);
        if pc + len > n {
            return Err(fail(Some(pc), format!("{op:?} needs {len} words: the code ends first")));
        }
        ops[pc] = Some(op);
        fields(m, p, op, i).map_err(|e| fail(Some(pc), format!("{op:?}: {e}")))?;
        aux(m, p, op, &code[pc..pc + len]).map_err(|e| fail(Some(pc), format!("{op:?}: {e}")))?;
        pc += len;
    }
    // The jumps land on instructions.
    let start = |t: i64| t >= 0 && (t as usize) < n && ops[t as usize].is_some();
    for pc in 0..n {
        if let Some(op) = ops[pc]
            && let Some(t) = jump_target(op, code, pc)
            && !start(t)
        {
            return Err(fail(Some(pc), format!("{op:?} jumps to {t}, which is no instruction of the function")));
        }
    }
    // The handlers cover whole instructions and continue at one. The unwinder takes the first
    // entry whose range holds the instruction: which one that is for each instruction is noted.
    let mut handler = Vec::new();
    if !p.handlers.is_empty() {
        handler = vec![0u32; n];
        for (hi, h) in p.handlers.iter().enumerate().rev() {
            let (s, e, t) = (h.start as usize, h.end as usize, h.target as usize);
            let bound = |x: usize| x == n || (x < n && ops[x].is_some());
            if !(s < e && e <= n && bound(s) && bound(e)) {
                return Err(fail(None, format!("handler {hi} covers {s}..{e}, which is not a run of instructions of the function")));
            }
            if !start(t as i64) {
                return Err(fail(None, format!("handler {hi} continues at {t}, which is no instruction of the function")));
            }
            if h.reg as usize >= p.nregs as usize {
                return Err(fail(None, format!("handler {hi} puts the exception in r{}, past the {} registers", h.reg, p.nregs)));
            }
            for w in &mut handler[s..e] {
                *w = hi as u32 + 1;
            }
        }
    }
    Ok(Decoded { ops, handler })
}

/// The function's numbers, as the call and the frame rules use them.
fn header(m: &ModuleInfo, p: &Proto) -> Result<(), Fail> {
    let bad = |what: String| Err(fail(None, what));
    if p.code.is_empty() {
        return bad("no code: a call enters at word 0".into());
    }
    if p.code.len() >= i32::MAX as usize {
        return bad("more code than a jump offset reaches".into());
    }
    // `this` is register 0 and the parameters follow: a call fills the missing ones (and gathers
    // a rest parameter) inside the frame.
    if p.nregs == 0 || p.nparams as usize + 1 > p.nregs as usize {
        return bad(format!("{} registers cannot hold `this` and {} parameters", p.nregs, p.nparams));
    }
    if p.rest && p.nparams == 0 {
        return bad("a rest parameter without parameters".into());
    }
    // A closure's header counts its captured variables in a byte (`new_closure_raw`).
    if p.upvals.len() > u8::MAX as usize {
        return bad(format!("{} captured variables, more than 255", p.upvals.len()));
    }
    let f = p.flags;
    if f & !(CTOR | CLASS | DERIVED | FORWARD | NEW_TARGET | GENERATOR | ASYNC) != 0 {
        return bad(format!("unknown flags {f:#x}"));
    }
    // A generator's or an async function's frame is a generator object's (`GenStart`): no
    // `new` enters it, and its class machinery would not find what it expects. (`NEW_TARGET`
    // without `CTOR` is an async function that reads `new.target`: `new` never hands it one.)
    if f & (GENERATOR | ASYNC) != 0 && f & (CTOR | CLASS | DERIVED | FORWARD) != 0 {
        return bad(format!("flags {f:#x}: a generator or async function that is a constructor"));
    }
    if (f & CLASS != 0 && f & CTOR == 0) || (f & DERIVED != 0 && f & CLASS == 0) || (f & FORWARD != 0 && f & DERIVED == 0) {
        return bad(format!("flags {f:#x}: a class flag without the one it implies"));
    }
    if let Some(sig) = &p.sig {
        if sig.params.len() != p.nparams as usize {
            return bad(format!("a signature of {} parameters for a function of {}", sig.params.len(), p.nparams));
        }
        // A typed function trusts its parameters and returns its type on every path: it is an
        // ordinary function that a call enters (no rest parameter gathered by the call, no
        // generator frame, no class).
        if sig.typed() && (p.rest || f & (GENERATOR | ASYNC | CLASS | DERIVED | FORWARD) != 0) {
            return bad(format!("a typed signature on a function with flags {f:#x}{}", if p.rest { " and a rest parameter" } else { "" }));
        }
    }
    // A class's layout (`Proto::layout_fields`): a class's constructor, within the size `new` gives
    // an instance, each a name of its own (its kind any: a typed layout's slots start as zeros of
    // theirs, `func::alloc_object`, and every store converts).
    if !p.layout_fields.is_empty() {
        if f & CLASS == 0 {
            return bad(format!("layout fields on a function with flags {f:#x}, not a class's constructor"));
        }
        if p.layout_fields.len() > crate::func::MAX_LAYOUT_FIELDS {
            return bad(format!("{} layout fields, past {}", p.layout_fields.len(), crate::func::MAX_LAYOUT_FIELDS));
        }
        for (i, &(key, _)) in p.layout_fields.iter().enumerate() {
            if key >= m.atoms || crate::rt::is_symbol_key(key) || key == crate::rt::ATOM_PROTO {
                return bad(format!("layout field {i} is atom {key}, which is no field's name"));
            }
            if p.layout_fields[..i].iter().any(|(k, _)| *k == key) {
                return bad(format!("layout field {i} has the name of one before it"));
            }
        }
    }
    // The values of a base class's fields once its initialisers ran (`Proto::layout_values`),
    // which `NewStruct` and `InitFields` write into an instance's slots: one for each layout field, no heap
    // value (nothing counts it), a number's field's a number of its kind (the slot's invariant,
    // `structs.rs`).
    if !p.layout_values.is_empty() {
        if p.layout_values.len() != p.layout_fields.len() || f & DERIVED != 0 {
            return bad(format!("{} layout values for {} layout fields on a function with flags {f:#x}", p.layout_values.len(), p.layout_fields.len()));
        }
        for (i, (v, (_, kind))) in p.layout_values.iter().zip(p.layout_fields.iter()).enumerate() {
            let fits = match kind {
                crate::vm::Ty::F64 => v.is_double(),
                crate::vm::Ty::I32 => v.is_int(),
                crate::vm::Ty::Dyn => true,
            };
            if !valid_element(*v) || !fits {
                return bad(format!("layout value {i} ({v:?}) is no constant a field of kind {kind:?} holds"));
            }
        }
    }
    Ok(())
}

/// The fields of the instruction word, by the opcode's form.
fn fields(m: &ModuleInfo, p: &Proto, op: Op, i: u32) -> Result<(), String> {
    let check = |f: Field, v: usize, name: &str| -> Result<(), String> {
        let ok = match f {
            Field::No => v == 0,
            Field::Reg => v < p.nregs as usize,
            Field::Count | Field::Imm | Field::Mode => true,
            Field::Konst => v < p.k.len(),
            Field::Slot => v < m.slots,
            Field::Func => v < m.protos.len(),
            Field::Up => v < p.upvals.len(),
            Field::Array => v < p.arrays.len(),
        };
        if ok {
            return Ok(());
        }
        Err(match f {
            Field::No => format!("{name} is {v}: the field is not used and must be 0"),
            Field::Reg => format!("{name} is r{v}, past the {} registers", p.nregs),
            Field::Konst => format!("{name} is constant {v}, past the {} constants", p.k.len()),
            Field::Slot => format!("{name} is slot {v}, past the module's {} slots", m.slots),
            Field::Func => format!("{name} is function {v}, past the module's {} functions", m.protos.len()),
            Field::Up => format!("{name} is captured variable {v}, past the {} the function has", p.upvals.len()),
            Field::Array => format!("{name} is array template {v}, past the {} the function has", p.arrays.len()),
            _ => unreachable!(),
        })
    };
    match opcode::form(op).layout {
        Layout::Abc(a, b, c) => {
            check(a, opcode::a(i), "A")?;
            check(b, opcode::b(i), "B")?;
            check(c, opcode::c(i), "C")
        }
        Layout::Abx(a, bx) => {
            check(a, opcode::a(i), "A")?;
            check(bx, opcode::bx(i), "Bx")
        }
        Layout::J => Ok(()),
    }
}

/// The AUX words of the instruction `w` (its words, the instruction first).
fn aux(m: &ModuleInfo, p: &Proto, op: Op, w: &[u32]) -> Result<(), String> {
    let atom = |a: u32, what: &str| -> Result<(), String> {
        if a < m.atoms { Ok(()) } else { Err(format!("{what} is atom {a}, which names nothing (the runtime has {})", m.atoms)) }
    };
    let zero = |words: &[u32], what: &str| -> Result<(), String> {
        if words.iter().all(|x| *x == 0) { Ok(()) } else { Err(format!("{what} is not empty at load")) }
    };
    match opcode::form(op).aux {
        // `InitFields` writes the running constructor's `layout_values` into an object of its
        // instance shape (`classes::init_fields`): a base class's constructor that has them.
        Aux::Jump if op == Op::InitFields => {
            let f = p.flags;
            if f & (CLASS | CTOR) != CLASS | CTOR || f & (DERIVED | FORWARD) != 0 || p.layout_values.is_empty() {
                Err(format!("in a function with flags {f:#x} and {} layout values: no base class's constructor with its fields' values", p.layout_values.len()))
            } else {
                Ok(())
            }
        }
        Aux::None | Aux::Jump => Ok(()),
        Aux::Atom => atom(w[1], "the name"),
        Aux::Key => {
            // An atom, or a register with the top bit (`SUPER_KEY_REG`), nothing else in the word.
            if w[1] & SUPER_KEY_REG == 0 {
                atom(w[1], "the key")
            } else if w[1] & !(SUPER_KEY_REG | 0xff) != 0 {
                Err(format!("the key word {:#x} is neither an atom nor a register", w[1]))
            } else if (w[1] & 0xff) as usize >= p.nregs as usize {
                Err(format!("the key is r{}, past the {} registers", w[1] & 0xff, p.nregs))
            } else {
                Ok(())
            }
        }
        // `CallI`: the arguments and the result's representation (`imports::calli_mode`), which
        // the flow's rule holds to its import's signature (an unreachable one is never read).
        Aux::Mode if op == Op::CallI => {
            if w[1] >> 8 <= 2 { Ok(()) } else { Err(format!("the mode {:#x} names no representation", w[1])) }
        }
        // `DefPriv`: a field (0) or a class's brand (1).
        Aux::Mode => {
            if w[1] <= crate::interp::PRIV_BRAND { Ok(()) } else { Err(format!("mode {} is neither a field nor a brand", w[1])) }
        }
        // `Class`: bit 0 the heritage, bits 8..16 the instances' properties.
        Aux::ClassInfo => {
            if w[1] & !0xff01 == 0 { Ok(()) } else { Err(format!("the class word {:#x} has bits that mean nothing", w[1])) }
        }
        Aux::Shape => {
            // The shape the compiler made for the literal (`rt::literal_shape`): one value of the
            // C `NewObj` moves in for each of its keys, in its inline slots (a value past the keys
            // would be released by nothing: an object releases its keys' slots).
            let s = (w[1] as u64 | (w[2] as u64) << 32) as *const crate::rt::Shape;
            if !crate::shape::is_literal_shape(s) {
                return Err(format!("{s:p} is not the shape of an object literal"));
            }
            let (cap, keys) = unsafe { ((*s).inline_cap as usize, (*s).keys.len()) };
            let c = opcode::c(w[0]);
            if c != keys || keys > cap {
                return Err(format!("{c} values into a shape of {keys} keys and {cap} inline slots"));
            }
            Ok(())
        }
        Aux::PropCache => {
            atom(w[1], "the name")?;
            zero(&w[2..7], "the inline cache")
        }
        Aux::PrivCache => zero(&w[1..5], "the cache"),
        Aux::PrivCheck => {
            zero(&w[1..4], "the cache")?;
            atom(w[4], "the member's name")
        }
        Aux::FieldNum => {
            atom(w[1], "the field's name")?;
            zero(&w[2..4], "the cache")
        }
        // An element's field read: the slot word is the compiler's guess in its low byte, as a
        // field instruction's C is, and the field's kind.
        Aux::ElemField => {
            atom(w[1], "the field's name")?;
            zero(&w[2..4], "the cache")?;
            let kind = w[4] & !0xff;
            if kind == 0 || kind == crate::interp::ELEM_FIELD_I32 || kind == crate::interp::ELEM_FIELD_PROP {
                Ok(())
            } else {
                Err(format!("the slot word {:#x} has bits that mean nothing", w[4]))
            }
        }
        // The miss is a jump (`jump_target`).
        Aux::Field => {
            atom(w[1], "the field's name")?;
            zero(&w[2..4], "the cache")
        }
        Aux::Struct => new_struct(m, w),
        // An inlined method's guard (`interp/guards.rs`): a function of the module, the miss a
        // jump (`jump_target`).
        Aux::FnGuard => function(m, w[1]),
        // An inlined getter's: the property's name, its cache empty, the getter's function.
        Aux::GetterGuard => {
            atom(w[1], "the name")?;
            zero(&w[2..7], "the inline cache")?;
            function(m, w[7])
        }
    }
}

/// A function of the module named in an AUX word.
fn function(m: &ModuleInfo, f: u32) -> Result<(), String> {
    if (f as usize) < m.protos.len() { Ok(()) } else { Err(format!("the function is {f}, past the module's {}", m.protos.len())) }
}

/// `NewStruct`'s words (`calls::new_struct`): its constructor is a base class's of a layout of at
/// most `NEW_STRUCT_FIELDS` fields with their values (`Proto::layout_values`); each field takes an argument of the
/// window (B of them) or none (its dense bits `NEW_STRUCT_NONE`, its argument's bits 0), no
/// argument two fields (a reference's count moves into its field); only a reference field makes
/// an array dense, of one of the two kinds; the bits past the fields are 0. The miss is a jump
/// (`jump_target`).
fn new_struct(m: &ModuleInfo, w: &[u32]) -> Result<(), String> {
    use crate::interp::{NEW_STRUCT_FIELDS, NEW_STRUCT_NONE};
    let f = w[1] as usize;
    let Some(q) = m.protos.get(f) else { return Err(format!("the constructor is function {f}, past the module's {}", m.protos.len())) };
    let fields = &q.layout_fields;
    if q.flags & (CLASS | CTOR) != CLASS | CTOR || q.flags & (DERIVED | FORWARD) != 0 || q.layout_values.is_empty() || fields.len() > NEW_STRUCT_FIELDS {
        return Err(format!("fn#{f} is no base class of a layout with its values of 1 to {NEW_STRUCT_FIELDS} fields"));
    }
    let nargs = opcode::b(w[0]) as u32;
    let (map, dense) = (w[2] as u64 | (w[3] as u64) << 32, w[4]);
    let mut taken = 0u32;
    for j in 0..NEW_STRUCT_FIELDS {
        let (arg, d) = (((map >> (4 * j)) & 0xF) as u32, (dense >> (2 * j)) & 3);
        if j >= fields.len() {
            if arg != 0 || d != 0 {
                return Err(format!("field {j} of a struct of {}", fields.len()));
            }
            continue;
        }
        // No argument: its four bits 0.
        if d == NEW_STRUCT_NONE {
            if arg != 0 {
                return Err(format!("field {j} takes no argument, but names argument {arg}"));
            }
            continue;
        }
        if arg >= nargs || taken & (1 << arg) != 0 {
            return Err(format!("field {j} takes argument {arg} of {nargs}, or one another field takes"));
        }
        taken |= 1 << arg;
        if d != 0 && fields[j].1 != crate::vm::Ty::Dyn {
            return Err(format!("field {j} makes no dense array of kind {d}"));
        }
    }
    // (Sixteen fields take the whole word.)
    if dense.checked_shr(2 * NEW_STRUCT_FIELDS as u32).unwrap_or(0) != 0 {
        return Err(format!("the dense word {dense:#x} has bits that mean nothing"));
    }
    Ok(())
}
