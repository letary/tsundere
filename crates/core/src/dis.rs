//! Disassembler (`tsun-dev dis`). It decodes by each opcode's operand form (`opcode::Form`, from the
//! opcode table), so every field prints as what it is: `r3` a register, `k2 (1.5)` a constant,
//! `#-1` an immediate, `x4` a count, `m1` a mode, `slot:name`, `fn#2`, `up1`, `a0 (5 values)`
//! an array template, `-> 17` a jump.

use crate::interp::{OP_NAMES, SUPER_KEY_REG, TYPEOF_NAMES};
use crate::opcode::{self, Aux, Field, Layout, Op};
use crate::vm::{Module, Proto, SlotTy};
use std::fmt::Write;

pub fn module(m: &Module) -> String {
    // The names of properties are atoms (rt.rs).
    let _rt = crate::rt::lock();
    let mut out = String::new();
    // What it imports from its host (`imports.rs`).
    let t = m.imports();
    for b in &t.bridges {
        let _ = writeln!(out, "bridge {} (level {})", b.name, b.level);
    }
    for (i, f) in t.functions.iter().enumerate() {
        let sig = f.sig.as_ref().map(|s| format!(" {:?} -> {:?}", s.params.iter().map(|p| (p.kind, p.elem, p.flags)).collect::<Vec<_>>(), (s.result.kind, s.result.elem, s.result.flags))).unwrap_or_default();
        let _ = writeln!(out, "import #{i} {}{}{sig}", t.bridges.get(f.bridge as usize).map_or("?", |b| b.name.as_str()).to_string() + "." + &f.name, if f.optional { " (optional)" } else { "" });
    }
    for (i, p) in m.protos().iter().enumerate() {
        proto(&mut out, i, p, m);
    }
    out
}

/// An atom's text, or what it is when it names nothing (bytecode that was not verified).
fn atom(a: u32) -> String {
    if a < crate::rt::atom_count() { crate::rt::atom_name(a) } else { format!("<atom {a}>") }
}

fn proto(out: &mut String, index: usize, p: &Proto, m: &Module) {
    let sig = match &p.sig {
        Some(s) => format!(", sig {:?} -> {:?}", s.params, s.ret),
        None => String::new(),
    };
    // A class's layout with typed fields (`Proto::layout_fields`).
    let fields = if p.layout_fields.iter().any(|(_, t)| *t != crate::vm::Ty::Dyn) {
        let f: Vec<String> = p.layout_fields.iter().map(|(k, t)| if *t == crate::vm::Ty::Dyn { atom(*k) } else { format!("{}: {t:?}", atom(*k)) }).collect();
        // The values its fields' initialisers give, for a `new` made without its call
        // (`Proto::layout_values`).
        let values = if p.layout_values.is_empty() {
            String::new()
        } else {
            let v: Vec<String> = p.layout_values.iter().map(|v| format!("{v:?}")).collect();
            format!(" = [{}]", v.join(", "))
        };
        format!(", layout {{{}}}{values}", f.join(", "))
    } else {
        String::new()
    };
    // The real name a stack shows, when the function has one (`trace.rs`).
    let real = p.real_name.as_deref().map(|r| format!(" `{r}`")).unwrap_or_default();
    let _ = writeln!(out, "fn #{index} {}{real} (params {}, regs {}{sig}{fields})", p.name, p.nparams, p.nregs);
    let mut pc = 0;
    while pc < p.code.len() {
        let i = p.code[pc];
        let Some(op) = opcode::decode(i) else {
            let _ = writeln!(out, "  {pc:4}  <bad opcode {:#04x}>", i as u8);
            pc += 1;
            continue;
        };
        let form = opcode::form(op);
        let len = opcode::len(op);
        let _ = write!(out, "  {pc:4}  {:<9}", OP_NAMES[op as usize]);
        let field = |out: &mut String, f: Field, v: usize, signed: i32| {
            let _ = match f {
                Field::No => Ok(()),
                Field::Reg => write!(out, " r{v}"),
                Field::Count => write!(out, " x{v}"),
                Field::Mode => write!(out, " m{v}"),
                Field::Imm => write!(out, " #{signed}"),
                Field::Konst => match p.k.get(v) {
                    // SAFETY: the proto owns its constants (`Proto::new`), alive while `m` is borrowed.
                    Some(k) => write!(out, " k{v} ({})", unsafe { crate::value::debug_text(*k) }),
                    None => write!(out, " k{v} (none)"),
                },
                Field::Slot => match (m.slots().get(v), m.slot_types().get(v)) {
                    (Some(name), Some(SlotTy::Dyn)) => write!(out, " slot:{name}"),
                    (Some(name), Some(t)) => write!(out, " slot:{name} ({t:?})"),
                    _ => write!(out, " slot{v}"),
                },
                Field::Func => write!(out, " fn#{v}"),
                Field::Up => write!(out, " up{v}"),
                Field::Array => match p.arrays.get(v) {
                    Some(t) => write!(out, " a{v} ({} values)", t.len()),
                    None => write!(out, " a{v} (none)"),
                },
            };
        };
        match form.layout {
            // A `typeof` test names its type.
            Layout::Abc(..) if matches!(op, Op::JTypeOf | Op::JNTypeOf) => {
                field(out, Field::Reg, opcode::a(i), 0);
                let _ = match TYPEOF_NAMES.get(opcode::b(i)) {
                    Some(t) => write!(out, " {t:?}"),
                    None => write!(out, " m{}", opcode::b(i)),
                };
            }
            Layout::Abc(a, b, c) => {
                field(out, a, opcode::a(i), opcode::a(i) as i32);
                field(out, b, opcode::b(i), opcode::b(i) as i32);
                field(out, c, opcode::c(i), opcode::sc(i));
            }
            Layout::Abx(a, bx) => {
                field(out, a, opcode::a(i), opcode::a(i) as i32);
                field(out, bx, opcode::bx(i), opcode::sbx(i));
            }
            Layout::J => {
                let _ = write!(out, " -> {}", pc as isize + 1 + opcode::sj(i));
            }
        }
        if pc + len <= p.code.len() {
            let w = &p.code[pc..pc + len];
            let _ = match form.aux {
                Aux::None => Ok(()),
                Aux::Jump => write!(out, " -> {}", pc as isize + 2 + w[1] as i32 as isize),
                Aux::Atom => write!(out, " .{}", atom(w[1])),
                Aux::Key if w[1] & SUPER_KEY_REG != 0 => write!(out, " [r{}]", w[1] & 0xff),
                Aux::Key => write!(out, " .{}", atom(w[1])),
                Aux::Mode => write!(out, " mode {}", w[1]),
                Aux::ClassInfo => write!(out, " aux {:#x}", w[1]),
                Aux::Shape => {
                    let s = (w[1] as u64 | (w[2] as u64) << 32) as *const crate::rt::Shape;
                    // A typed literal's keys and kinds (docs/objects.md, "Literal layouts"), when
                    // the shape is one the registry knows (bytecode that was not verified may name
                    // anything).
                    let typed = crate::shape::is_literal_shape(s)
                        .then(|| unsafe { (*s).kinds.as_deref().map(|k| (&(*s).keys, k)) })
                        .flatten()
                        .map(|(keys, kinds)| {
                            let f: Vec<String> = keys.iter().zip(kinds).map(|(a, t)| if *t == crate::vm::Ty::Dyn { atom(*a) } else { format!("{}: {t:?}", atom(*a)) }).collect();
                            format!(" typed {{{}}}", f.join(", "))
                        })
                        .unwrap_or_default();
                    write!(out, " shape {:#x}{typed}", s as u64)
                }
                Aux::PropCache => write!(out, " .{}", atom(w[1])),
                Aux::PrivCache => Ok(()),
                Aux::PrivCheck => write!(out, " {}", atom(w[4])),
                Aux::Field => write!(out, " .{} miss -> {}", atom(w[1]), pc as isize + len as isize + crate::opcode::miss_offset(w[4])),
                Aux::FieldNum => write!(out, " .{}", atom(w[1])),
                Aux::ElemField => {
                    let kind = match w[4] & !0xff {
                        0 => "",
                        crate::interp::ELEM_FIELD_I32 => " i32",
                        crate::interp::ELEM_FIELD_PROP => " number",
                        _ => " ?",
                    };
                    write!(out, " .{} m{}{kind}", atom(w[1]), w[4] & 0xff)
                }
                Aux::Struct => write!(out, " fn#{} args {:#x} dense {:#x} miss -> {}", w[1], w[2] as u64 | (w[3] as u64) << 32, w[4], pc as isize + len as isize + w[5] as i32 as isize),
                Aux::FnGuard => write!(out, " fn#{} body -> {}", w[1], pc as isize + len as isize + w[2] as i32 as isize),
                Aux::GetterGuard => write!(out, " .{} fn#{} body -> {}", atom(w[1]), w[7], pc as isize + len as isize + w[8] as i32 as isize),
            };
        }
        out.push('\n');
        pc += len;
    }
    for h in &p.handlers {
        let _ = writeln!(out, "  catch {}..{} -> {} (r{})", h.start, h.end, h.target, h.reg);
    }
    // The declared kinds (`Proto::hints`): each instruction's index and the kind's code.
    if !p.hints.is_empty() {
        let shown: Vec<String> = p.hints.iter().map(|(pc, k)| format!("{pc}:{k}")).collect();
        let _ = writeln!(out, "  declared: {}", shown.join(" "));
    }
    // The first values of each template (`Debug`, which reads no cell: an unverified template
    // may hold anything).
    for (t, values) in p.arrays.iter().enumerate() {
        let shown: Vec<String> = values.iter().take(8).map(|v| format!("{v:?}")).collect();
        let more = if values.len() > 8 { ", ..." } else { "" };
        let _ = writeln!(out, "  array a{t}: [{}{more}]", shown.join(", "));
    }
}
