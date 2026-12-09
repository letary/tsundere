//! One random change to a compiled module's bytecode (an operand, an opcode, an AUX word, a jump,
//! two instructions swapped, the code cut, the header's numbers, a handler, a captured
//! variable's descriptor, a constant, an array template's value, a slot's type, a signature, a
//! class's field's kind or value, an object literal's slots' kinds, the import table), chosen by
//! a seed, and
//! its undo: what the
//! verifier's mutation fuzzer (`tests/verify-fuzz.ts`, through `tsun-dev fuzz-scan` / `fuzz-run`)
//! applies, one at a time, to see whether the verifier accepts anything the interpreter cannot
//! run safely. Built only with the `fuzz` feature.
//!
//! The same seed on the same compiled module gives the same change in any process (the change
//! is chosen by positions and numbers, never by an address), so a mutant found accepted by a scan
//! is rebuilt and run in a process of its own. `undo` restores the module exactly, constants'
//! counts included, so a scan applies thousands of changes to one compilation.

use crate::object::{decref_if_heap, incref_if_heap};
use crate::opcode::{self, Aux, Field, Layout, Op};
use crate::value::Value;
use crate::vm::{Handler, Module, SlotTy, Ty};

/// splitmix64: a seed's stream of numbers.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    /// A small change to `v`: -8..=8, never 0.
    fn delta(&mut self) -> i64 {
        let d = (self.below(8) + 1) as i64;
        if self.chance(50) { d } else { -d }
    }
}

/// What a change replaced, to put it back.
enum Undo {
    Words { f: usize, words: Vec<(usize, u32)> },
    Truncate { f: usize, tail: Vec<u32> },
    Header { f: usize, nregs: u8, nparams: u8, rest: bool, flags: u8, length: u8 },
    Handlers { f: usize, handlers: Vec<Handler> },
    Upvals { f: usize, upvals: Vec<(bool, u8)> },
    Konst { f: usize, i: usize, old: Value },
    Array { f: usize, t: usize, j: usize, old: Value },
    Slot { s: usize, old: SlotTy },
    Sig { f: usize, old: Option<crate::vm::Sig> },
    Fields { f: usize, layout: Box<[(u32, Ty)]>, values: Box<[Value]> },
    Imports { old: crate::imports::Imports },
    Nothing,
}

/// A change made: what it was (for a report) and how to undo it.
pub struct Mutation {
    pub what: String,
    undo: Undo,
}

/// The instruction starts of a function's code (which is whole: the module is the compiler's,
/// or a change has been undone).
fn starts(code: &[u32]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        out.push(pc);
        pc += opcode::decode(code[pc]).map_or(1, opcode::len);
    }
    out
}

/// Applies the change `seed` chooses to `m`.
///
/// # Safety
///
/// The module is not run unless `verify` accepts it after the change; `undo` is called before it
/// is dropped unless it is run.
pub unsafe fn mutate(m: &mut Module, seed: u64) -> Mutation {
    let mut r = Rng(seed ^ 0x5DEE_CE66_D1CE_4E5B);
    r.next();
    let nslots = m.slots().len();
    let nprotos = m.protos().len();
    let nimports = m.imports().functions.len();
    // A function, more likely the larger it is.
    let total: usize = m.protos().iter().map(|p| p.code.len()).sum();
    let mut at = r.below(total.max(1));
    let mut f = 0;
    for (i, p) in m.protos().iter().enumerate() {
        if at < p.code.len() {
            f = i;
            break;
        }
        at -= p.code.len();
    }
    let protos = unsafe { m.protos_mut() };
    let p = &mut protos[f];
    let st = starts(&p.code);
    let pick = st[r.below(st.len())];
    let i = p.code[pick];
    let op = opcode::decode(i).unwrap_or(Op::Move);
    let form = opcode::form(op);
    let len = opcode::len(op).min(p.code.len() - pick);
    let words = |p: &crate::vm::Proto, at: &[usize]| at.iter().map(|&w| (w, p.code[w])).collect::<Vec<_>>();
    let kind = r.below(100);
    let (what, undo) = match kind {
        // A register operand: another register of the frame, or one just past it.
        0..=29 => {
            let fields: Vec<(u32, Field)> = match form.layout {
                Layout::Abc(a, b, c) => vec![(8, a), (16, b), (24, c)],
                Layout::Abx(a, _) => vec![(8, a)],
                Layout::J => vec![],
            };
            let regs: Vec<u32> = fields.iter().filter(|(_, f)| *f == Field::Reg).map(|(s, _)| *s).collect();
            let shift = if regs.is_empty() { [8, 16, 24][r.below(3)] } else { regs[r.below(regs.len())] };
            let n = p.nregs as usize;
            let v = if r.chance(85) { r.below(n) } else { n + r.below(4) } as u32 & 0xff;
            let old = words(p, &[pick]);
            p.code[pick] = (i & !(0xff << shift)) | v << shift;
            (format!("fn#{f} {pick} {op:?}: field at bit {shift} = {v}"), Undo::Words { f, words: old })
        }
        // Any operand byte or field: a small change or any value.
        30..=39 => {
            let shift = [8, 16, 24][r.below(3)];
            let old_v = (i >> shift) & 0xff;
            let v = if r.chance(50) { (old_v as i64 + r.delta()) as u32 & 0xff } else { r.below(256) as u32 };
            let old = words(p, &[pick]);
            p.code[pick] = (i & !(0xff << shift)) | v << shift;
            (format!("fn#{f} {pick} {op:?}: byte at bit {shift} = {v}"), Undo::Words { f, words: old })
        }
        // The opcode: another of the same length (it decodes), or any byte.
        40..=51 => {
            let same: Vec<usize> = (0..crate::interp::OP_NAMES.len()).filter(|&o| crate::interp::OP_LEN[o] as usize == opcode::len(op)).collect();
            let o = if r.chance(85) { same[r.below(same.len())] } else { r.below(256) };
            let old = words(p, &[pick]);
            p.code[pick] = (i & !0xff) | o as u32;
            (format!("fn#{f} {pick} {op:?} -> opcode {o}"), Undo::Words { f, words: old })
        }
        // An object literal's shape: another of the same keys and other kinds of slots (an
        // ordinary literal's made a typed one, or the reverse, or other kinds): the values `NewObj`
        // moves into a number's slot must be numbers of its kind.
        52..=61 if op == Op::NewObj && len == opcode::len(Op::NewObj) && r.chance(40) => {
            let s = (p.code[pick + 1] as u64 | (p.code[pick + 2] as u64) << 32) as *const crate::rt::Shape;
            if !crate::shape::is_literal_shape(s) {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            // SAFETY: a literal's shape lives for good.
            let (keys, cap) = unsafe { ((*s).keys.clone(), (*s).inline_cap) };
            if keys.is_empty() || keys.len() > crate::structs::MAX_FIELDS {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let fields: Vec<(u32, Ty)> = keys.iter().map(|k| (*k, [Ty::Dyn, Ty::F64, Ty::I32][r.below(3)])).collect();
            let t = crate::build::typed_literal_shape(&fields, cap) as u64;
            let old = words(p, &[pick + 1, pick + 2]);
            (p.code[pick + 1], p.code[pick + 2]) = (t as u32, (t >> 32) as u32);
            let kinds: Vec<String> = fields.iter().map(|f| format!("{:?}", f.1)).collect();
            (format!("fn#{f} {pick} NewObj: the shape's kinds = [{}]", kinds.join(", ")), Undo::Words { f, words: old })
        }
        // An inlined body's guard (`GuardFn`, `GuardGetter`): another function of the module, so
        // that the guard passes for closures the body was not compiled from.
        52..=61 if matches!(op, Op::GuardFn | Op::GuardGetter) && len == opcode::len(op) && r.chance(40) => {
            let at = pick + len - 2;
            let old = words(p, &[at]);
            let v = r.below(nprotos) as u32;
            p.code[at] = v;
            (format!("fn#{f} {pick} {op:?}: function = fn#{v}"), Undo::Words { f, words: old })
        }
        // An AUX word (a jump offset, an atom, a key, a cache word, a shape).
        52..=61 => {
            if len < 2 {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let w = pick + 1 + r.below(len - 1);
            let old_w = p.code[w];
            let v = match r.below(4) {
                0 => (old_w as i64 + r.delta()) as u32,
                1 => old_w ^ (1 << r.below(32)),
                2 => 0,
                _ => r.next() as u32,
            };
            let old = words(p, &[w]);
            p.code[w] = v;
            (format!("fn#{f} {pick} {op:?}: word {} = {v:#x}", w - pick), Undo::Words { f, words: old })
        }
        // A jump: its offset moved a little (a conditional jump's, a guard's miss: a typed
        // field's, `NewStruct`'s, an inlined body's).
        62..=67 => {
            let jumps: Vec<usize> = st.iter().copied().filter(|&s| {
                let o = opcode::decode(p.code[s]).unwrap_or(Op::Move);
                opcode::form(o).layout == Layout::J || opcode::form(o).aux == Aux::Jump || opcode::form(o).aux.has_miss()
            }).collect();
            if jumps.is_empty() {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let j = jumps[r.below(jumps.len())];
            let o = opcode::decode(p.code[j]).unwrap();
            let d = r.delta();
            let old;
            if opcode::form(o).layout == Layout::J {
                old = words(p, &[j]);
                let off = opcode::sj(p.code[j]) as i64 + d;
                p.code[j] = opcode::enc_j(o, off as i32);
            } else if opcode::form(o).aux.has_miss() {
                let last = j + opcode::len(o) - 1;
                old = words(p, &[last]);
                p.code[last] = (p.code[last] as i32 as i64 + d) as i32 as u32;
            } else {
                old = words(p, &[j + 1]);
                p.code[j + 1] = (p.code[j + 1] as i32 as i64 + d) as i32 as u32;
            }
            (format!("fn#{f} {j} {o:?}: jump {d:+}"), Undo::Words { f, words: old })
        }
        // Two instructions of the same length swapped.
        68..=72 => {
            let other: Vec<usize> = st.iter().copied().filter(|&s| s != pick && opcode::decode(p.code[s]).map(opcode::len) == Some(len)).collect();
            if other.is_empty() {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let q = other[r.below(other.len())];
            let at: Vec<usize> = (0..len).flat_map(|k| [pick + k, q + k]).collect();
            let old = words(p, &at);
            for k in 0..len {
                p.code.swap(pick + k, q + k);
            }
            (format!("fn#{f} {pick} <-> {q}"), Undo::Words { f, words: old })
        }
        // The code cut short.
        73..=75 => {
            let cut = if r.chance(70) { pick } else { r.below(p.code.len()) };
            let tail = p.code.split_off(cut);
            (format!("fn#{f} cut at {cut}"), Undo::Truncate { f, tail })
        }
        // The header's numbers.
        76..=80 => {
            let u = Undo::Header { f, nregs: p.nregs, nparams: p.nparams, rest: p.rest, flags: p.flags, length: p.length };
            let what = match r.below(5) {
                0 => {
                    p.nregs = (p.nregs as i64 + r.delta()).clamp(0, 255) as u8;
                    format!("fn#{f} nregs = {}", p.nregs)
                }
                1 => {
                    p.nparams = (p.nparams as i64 + r.delta()).clamp(0, 255) as u8;
                    format!("fn#{f} nparams = {}", p.nparams)
                }
                2 => {
                    p.rest = !p.rest;
                    format!("fn#{f} rest = {}", p.rest)
                }
                3 => {
                    p.flags ^= 1 << r.below(7);
                    format!("fn#{f} flags = {:#x}", p.flags)
                }
                _ => {
                    p.length = r.below(256) as u8;
                    format!("fn#{f} length = {}", p.length)
                }
            };
            (what, u)
        }
        // A handler entry.
        81..=85 => {
            if p.handlers.is_empty() {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let u = Undo::Handlers { f, handlers: p.handlers.clone() };
            let h = r.below(p.handlers.len());
            let e = &mut p.handlers[h];
            let what = match r.below(5) {
                0 => {
                    e.start = (e.start as i64 + r.delta()).max(0) as u32;
                    format!("fn#{f} handler {h} start = {}", e.start)
                }
                1 => {
                    e.end = (e.end as i64 + r.delta()).max(0) as u32;
                    format!("fn#{f} handler {h} end = {}", e.end)
                }
                2 => {
                    e.target = (e.target as i64 + r.delta()).max(0) as u32;
                    format!("fn#{f} handler {h} target = {}", e.target)
                }
                3 => {
                    e.reg = r.below(p.nregs as usize + 2) as u8;
                    format!("fn#{f} handler {h} reg = {}", e.reg)
                }
                _ => {
                    let other = r.below(p.handlers.len());
                    p.handlers.swap(h, other);
                    format!("fn#{f} handlers {h} <-> {other}")
                }
            };
            (what, u)
        }
        // A captured variable's descriptor.
        86..=89 => {
            if p.upvals.is_empty() {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let u = Undo::Upvals { f, upvals: p.upvals.clone() };
            let j = r.below(p.upvals.len());
            let what = if r.chance(40) {
                p.upvals[j].0 = !p.upvals[j].0;
                format!("fn#{f} upval {j} from_reg = {}", p.upvals[j].0)
            } else {
                p.upvals[j].1 = (p.upvals[j].1 as i64 + r.delta()).clamp(0, 255) as u8;
                format!("fn#{f} upval {j} index = {}", p.upvals[j].1)
            };
            (what, u)
        }
        // A value of an array template: another number or primitive, one of the function's
        // strings, or a pattern no constant may be (a template holds no heap value either).
        90..=94 if !p.arrays.is_empty() && r.chance(40) => {
            let t = r.below(p.arrays.len());
            if p.arrays[t].is_empty() {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let j = r.below(p.arrays[t].len());
            let old = p.arrays[t][j];
            let strings: Vec<Value> = p.k.iter().copied().filter(|v| v.is_string()).collect();
            let v = match r.below(9) {
                0 => Value::int(r.below(100) as i32),
                1 => Value::number(r.below(100) as f64 + 0.5),
                2 => Value::prim(r.below(4) as u32),
                3 if !strings.is_empty() => {
                    let s = strings[r.below(strings.len())];
                    unsafe { incref_if_heap(s) };
                    s
                }
                4 => Value(0x7FF8_0000_0000_0000 | (r.next() & 0xFFFF_FFFF) | 1),
                5 => Value::EXCEPTION,
                6 => Value::HOLE,
                7 => Value::symbol(crate::rt::SYM_ITERATOR),
                _ => Value(0xFFFC_0000_0000_0004 + r.below(8) as u64),
            };
            p.arrays[t][j] = v;
            (format!("fn#{f} array a{t} value {j} = {v:?} (was {old:?})"), Undo::Array { f, t, j, old })
        }
        // A constant of another kind: a number of the other representation, a primitive, another
        // of the function's strings, or a pattern no constant may be.
        90..=94 => {
            if p.k.is_empty() {
                return unsafe { mutate(m, seed.wrapping_add(0x1_0000_0000)) };
            }
            let ki = r.below(p.k.len());
            let old = p.k[ki];
            let strings: Vec<Value> = p.k.iter().copied().filter(|v| v.is_string()).collect();
            let v = match r.below(10) {
                0 => Value::int(r.below(100) as i32),
                1 => Value::number(r.below(100) as f64 + 0.5),
                2 => Value::prim(r.below(4) as u32),
                3 if !strings.is_empty() => {
                    let s = strings[r.below(strings.len())];
                    unsafe { incref_if_heap(s) };
                    s
                }
                // Patterns the verifier must refuse: a positive NaN with a payload, the VM's own
                // specials, a symbol, a string's cell tagged as an object or a cell.
                4 => Value(0x7FF8_0000_0000_0000 | (r.next() & 0xFFFF_FFFF) | 1),
                5 => Value::EXCEPTION,
                6 => Value::HOLE,
                7 => Value::symbol(crate::rt::SYM_ITERATOR),
                8 if old.is_string() => Value(old.0 & crate::value::PTR_MASK | 0xFFF8 << 48),
                _ => Value(0xFFFC_0000_0000_0004 + r.below(8) as u64),
            };
            p.k[ki] = v;
            (format!("fn#{f} constant {ki} = {v:?} (was {old:?})"), Undo::Konst { f, i: ki, old })
        }
        // A slot's type.
        95..=96 => {
            let s = r.below(nslots);
            let types = unsafe { m.slot_types_mut() };
            let old = types[s];
            types[s] = match r.below(5) {
                0 => SlotTy::Dyn,
                1 => SlotTy::F64,
                2 => SlotTy::I32,
                3 => SlotTy::Fn(r.below(nprotos) as u16),
                _ => SlotTy::Host(r.below(nimports + 1) as u16),
            };
            (format!("slot {s} type = {:?}", types[s]), Undo::Slot { s, old })
        }
        // A class's field's kind, of its layout: a typed layout's slots are the runtime's to keep
        // numbers, whatever the kinds say. Or the values of a layout's fields (`NewStruct` and
        // `InitFields` write them into an instance's slots): one of another kind, a string (a
        // heap value nothing counts), the list made or dropped.
        97..=98 if !p.layout_fields.is_empty() && r.chance(50) => {
            let u = Undo::Fields { f, layout: p.layout_fields.clone(), values: p.layout_values.clone() };
            let ty = [Ty::Dyn, Ty::F64, Ty::I32][r.below(3)];
            let string = p.k.iter().copied().find(|v| v.is_string());
            let what = if !p.layout_values.is_empty() && r.chance(50) {
                let k = r.below(p.layout_values.len());
                let v = match r.below(5) {
                    0 => Value::int(r.next() as i32),
                    1 => Value::number([0.0, -0.0, 1.5, f64::NAN, f64::INFINITY][r.below(5)]),
                    2 => Value::prim(r.below(4) as u32),
                    3 if string.is_some() => string.unwrap(),
                    _ => Value::double(r.below(1000) as f64),
                };
                p.layout_values[k] = v;
                format!("fn#{f} layout value {k} = {v:?}")
            } else if !p.layout_fields.is_empty() && r.chance(20) {
                p.layout_values = if p.layout_values.is_empty() { p.layout_fields.iter().map(|_| Value::int(r.below(3) as i32)).collect() } else { Box::new([]) };
                format!("fn#{f} layout values = {:?}", p.layout_values)
            } else {
                let k = r.below(p.layout_fields.len());
                p.layout_fields[k].1 = ty;
                format!("fn#{f} layout field {k} kind = {ty:?}")
            };
            (what, u)
        }
        // A signature.
        97..=98 => {
            let old = p.sig.clone();
            let ty = |r: &mut Rng| [Ty::Dyn, Ty::F64, Ty::I32][r.below(3)];
            match &mut p.sig {
                Some(sig) if r.chance(70) => {
                    if !sig.params.is_empty() && r.chance(60) {
                        let k = r.below(sig.params.len());
                        sig.params[k] = ty(&mut r);
                    } else {
                        sig.ret = ty(&mut r);
                    }
                }
                _ => {
                    let params = (0..p.nparams).map(|_| ty(&mut r)).collect();
                    p.sig = Some(crate::vm::Sig { params, ret: ty(&mut r) });
                }
            }
            (format!("fn#{f} sig = {:?}", p.sig), Undo::Sig { f, old })
        }
        // The import table: a declared type, a flag, a signature dropped or made, a bridge, a
        // level, two imports swapped.
        99 if nimports > 0 => {
            let t = unsafe { m.imports_mut() };
            let old = t.clone();
            let i = r.below(nimports);
            let kinds = crate::imports::DECLARED;
            let ty = |r: &mut Rng| crate::host::TypeDesc { kind: kinds[r.below(kinds.len())], elem: r.below(12) as u8 * (r.below(3) == 0) as u8, flags: (r.below(4) == 0) as u8 };
            let what = match r.below(7) {
                0 => {
                    if let Some(s) = &mut t.functions[i].sig
                        && !s.params.is_empty()
                    {
                        let k = r.below(s.params.len());
                        s.params[k] = ty(&mut r);
                    }
                    format!("import {i} a parameter's type")
                }
                1 => {
                    if let Some(s) = &mut t.functions[i].sig {
                        s.result = ty(&mut r);
                    }
                    format!("import {i} its result's type")
                }
                2 => {
                    t.functions[i].optional = !t.functions[i].optional;
                    format!("import {i} optional = {}", t.functions[i].optional)
                }
                3 => {
                    t.functions[i].sig = match t.functions[i].sig.take() {
                        Some(_) => None,
                        None => Some(crate::imports::ImportSig { params: (0..r.below(5)).map(|_| ty(&mut r)).collect(), result: ty(&mut r) }),
                    };
                    format!("import {i} signature = {:?}", t.functions[i].sig)
                }
                4 => {
                    t.functions[i].bridge = r.below(t.bridges.len() + 1) as u32;
                    format!("import {i} bridge = {}", t.functions[i].bridge)
                }
                5 => {
                    let j = r.below(nimports);
                    t.functions.swap(i, j);
                    format!("imports {i} <-> {j}")
                }
                _ => {
                    if let Some(s) = &mut t.functions[i].sig {
                        if !s.params.is_empty() && r.chance(50) {
                            s.params.pop();
                        } else {
                            s.params.push(ty(&mut r));
                        }
                    }
                    format!("import {i} a parameter more or fewer")
                }
            };
            (what, Undo::Imports { old })
        }
        _ => ("nothing".to_string(), Undo::Nothing),
    };
    Mutation { what, undo }
}

/// Puts back what `mutate` changed.
///
/// # Safety
///
/// `mutation` is the last change made to `m`.
pub unsafe fn undo(m: &mut Module, mutation: Mutation) {
    unsafe {
        match mutation.undo {
            Undo::Slot { s, old } => m.slot_types_mut()[s] = old,
            Undo::Imports { old } => *m.imports_mut() = old,
            other => {
                let protos = m.protos_mut();
                match other {
                    Undo::Words { f, words } => {
                        for (w, v) in words.into_iter().rev() {
                            protos[f].code[w] = v;
                        }
                    }
                    Undo::Truncate { f, tail } => protos[f].code.extend(tail),
                    Undo::Header { f, nregs, nparams, rest, flags, length } => {
                        let p = &mut protos[f];
                        (p.nregs, p.nparams, p.rest, p.flags, p.length) = (nregs, nparams, rest, flags, length);
                    }
                    Undo::Handlers { f, handlers } => protos[f].handlers = handlers,
                    Undo::Upvals { f, upvals } => protos[f].upvals = upvals,
                    Undo::Konst { f, i, old } => {
                        let now = core::mem::replace(&mut protos[f].k[i], old);
                        // Only a string copied in took a count; anything else is no heap value,
                        // or the string's cell retagged (no count).
                        if now.is_string() {
                            decref_if_heap(now);
                        }
                    }
                    Undo::Array { f, t, j, old } => {
                        let now = core::mem::replace(&mut protos[f].arrays[t][j], old);
                        if now.is_string() {
                            decref_if_heap(now);
                        }
                    }
                    Undo::Sig { f, old } => protos[f].sig = old,
                    Undo::Fields { f, layout, values } => {
                        protos[f].layout_fields = layout;
                        // A string put there is a constant's, with no count of its own.
                        protos[f].layout_values = values;
                    }
                    Undo::Slot { .. } | Undo::Imports { .. } | Undo::Nothing => {}
                }
            }
        }
    }
}

impl Mutation {
    /// The constant a change put in, when the module is run as changed: a string copied in holds
    /// its own count, which the function releases with its constants. Nothing to do; this
    /// exists to say so.
    pub fn keep(self) {}
}
