//! Host imports (docs/host-imports.md): the functions a program imports from its host's bridges
//! (`import { setPosition } from "host:gl"`), the table a module carries of them (`Imports`), the
//! bridges a host gives a context (`Vm::bridge_level`, `Vm::bridge_set`), and the link that puts
//! each import's function into its module slot when the module is loaded (`Vm::link`), or answers
//! every problem (`LinkError`: each one's kind, bridge, function and line), which a host tells
//! from a thrown exception without reading its text (`vm::NotRun::Link`).
//!
//! **The table.** A module names the bridges it needs, each with the least level it needs (0: any
//! level), and the functions it imports, each by its bridge and its name, with the signature the
//! program declared for it (none: the program says nothing of its types) and whether it is
//! optional (the program tests it before it calls it). Each import is a module slot of type
//! `SlotTy::Host(i)`, `i` its index here: what the slot holds from the link on is the host's
//! function, or undefined for an optional import the host lacks. Nothing writes the slot after
//! (the verifier refuses a `SetMod` of it), so a call through it needs no lookup and compiled
//! code knows the function when it is compiled.
//!
//! **A declared signature** is in the host's terms (`host::TypeDesc`), with only the kinds a
//! program can tell apart (`DECLARED`): each number type, `Bool`, `String`, `View` of an element
//! kind, `Callback`, `Value` (anything else: an object, a host object, a struct), `Rest` (the last
//! parameter only), `Undefined` (a result only); `OPTIONAL` on a parameter (it may be missing,
//! undefined or null) or the result (it may be null).
//!
//! **Matching** (`matches`): a host's function that declares a signature must have the same
//! arguments (its parameters that take one: not the context, not `this`), each of the same class
//! (`class`: a number type is its own class, and so are `Bool`, the strings (`Str`, `String`), a
//! view of one element kind (a `Uint8ClampedArray` is a `Uint8Array`'s), `Callback`, `Rest`;
//! `Value`, `Persistent`, `Host`, `Struct`, `Made` and `Array` are one class, a value the program
//! does not describe) and the same `OPTIONAL` flag, the same count of required arguments, and a
//! result of the same class and flag. Strict where calls depend on it: an `f32` is no `f64` (the
//! raw entry takes a single), a `u32` no `i32`. A function that declares none (an untyped one, a
//! builtin) links to any declaration: it converts its arguments itself, has no fast or raw entry
//! for a typed call to depend on, and a typed call holds it to the declared result at run time
//! (`interp/calls.rs`, `op_calli`).
//!
//! **The typed call** (`ImportSig::typed`): an import whose parameters are all numbers and
//! booleans (none optional) and whose result is a number, a boolean or undefined (not optional)
//! is called by `CallI` with its arguments in typed registers (a double, an int32, a value for a
//! boolean) and its result in one (`Rep`).

use crate::host::{Signature, TypeDesc, TypeKind};
use crate::value::Value;
use crate::vm::{SlotTy, Vm};
use std::collections::HashMap;

/// A bridge a module names: its name and the least level of it the module needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bridge {
    pub name: String,
    pub level: u32,
}

/// A function a module imports from a bridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// Its bridge: an index into `Imports::bridges`.
    pub bridge: u32,
    /// Its name in the bridge (the program's local name is the slot's).
    pub name: String,
    /// The signature the program declared, if it declared one.
    pub sig: Option<ImportSig>,
    /// The host may lack it: the slot then holds undefined.
    pub optional: bool,
}

/// A declared signature: the arguments the program passes, in order, and the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSig {
    pub params: Vec<TypeDesc>,
    pub result: TypeDesc,
}

/// A module's import table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imports {
    pub bridges: Vec<Bridge>,
    pub functions: Vec<Import>,
}

/// How a typed call (`CallI`) holds a value: any value, a double, an int32.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Rep {
    Value = 0,
    F64 = 1,
    I32 = 2,
}

impl Rep {
    pub fn of(n: u32) -> Option<Rep> {
        match n {
            0 => Some(Rep::Value),
            1 => Some(Rep::F64),
            2 => Some(Rep::I32),
            _ => None,
        }
    }
}

/// `CallI`'s mode word: the arguments and the result's representation.
pub const fn calli_mode(nargs: usize, result: Rep) -> u32 {
    nargs as u32 | (result as u32) << 8
}

/// The kinds a program declares (the representative of each class), in the order of their codes
/// in a bytecode file.
pub const DECLARED: [TypeKind; 17] = [
    TypeKind::F64,
    TypeKind::F32,
    TypeKind::I32,
    TypeKind::U32,
    TypeKind::I16,
    TypeKind::U16,
    TypeKind::I8,
    TypeKind::U8,
    TypeKind::I64,
    TypeKind::U64,
    TypeKind::Bool,
    TypeKind::String,
    TypeKind::View,
    TypeKind::Callback,
    TypeKind::Value,
    TypeKind::Rest,
    TypeKind::Undefined,
];

/// The code of a declared kind in a file (`DECLARED`'s index).
pub fn code_of(kind: TypeKind) -> Option<u8> {
    DECLARED.iter().position(|k| *k == kind).map(|i| i as u8)
}

/// The element kinds a view names: those of the typed arrays (`typedarray::Elem`'s numbers).
pub const ELEMS: u8 = 11;

/// What a program can tell of a type: the class matching compares (see the module comment).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Num(TypeKind),
    Bool,
    String,
    View(u8),
    Callback,
    Value,
    Rest,
    Undefined,
}

fn class(t: TypeDesc) -> Option<Class> {
    use TypeKind::*;
    Some(match t.kind {
        F64 | F32 | I32 | U32 | I16 | U16 | I8 | U8 | I64 | U64 => Class::Num(t.kind),
        Bool => Class::Bool,
        Str | String => Class::String,
        // A `Uint8ClampedArray` is taken where a `Uint8Array` is (`u8`'s views).
        View => Class::View(if t.elem == 2 { 1 } else { t.elem }),
        Callback => Class::Callback,
        Value | Persistent | Host | Struct | Made | Array => Class::Value,
        Rest => Class::Rest,
        Undefined => Class::Undefined,
        Context => return None,
    })
}

/// How a typed call passes an argument of this kind (`None`: not a typed call's).
pub fn arg_rep(kind: TypeKind) -> Option<Rep> {
    use TypeKind::*;
    match kind {
        F64 | F32 | I64 | U64 => Some(Rep::F64),
        I32 | U32 | I16 | U16 | I8 | U8 => Some(Rep::I32),
        Bool => Some(Rep::Value),
        _ => None,
    }
}

/// How a typed call holds a result of this kind: a number in the representation that holds every
/// value of it exactly (a `u32` past 2^31 and a 64-bit integer as a double, as their values are).
pub fn result_rep(kind: TypeKind) -> Option<Rep> {
    use TypeKind::*;
    match kind {
        F64 | F32 | U32 | I64 | U64 => Some(Rep::F64),
        I32 | I16 | U16 | I8 | U8 => Some(Rep::I32),
        Bool | Undefined => Some(Rep::Value),
        _ => None,
    }
}

impl ImportSig {
    /// The arguments it requires: up to its last one that is not optional (a rest takes none).
    pub fn required(&self) -> usize {
        self.params.iter().rposition(|t| t.kind != TypeKind::Rest && t.flags & TypeDesc::OPTIONAL == 0).map_or(0, |i| i + 1)
    }

    /// How a typed call (`CallI`) passes each argument and holds the result, when it is one's.
    pub fn typed(&self) -> Option<(Vec<Rep>, Rep)> {
        if self.result.flags != 0 {
            return None;
        }
        let result = result_rep(self.result.kind)?;
        let mut args = Vec::with_capacity(self.params.len());
        for p in &self.params {
            if p.flags != 0 {
                return None;
            }
            args.push(arg_rep(p.kind)?);
        }
        Some((args, result))
    }

    /// Whether it is one a program can declare (`DECLARED`, its flags and elements); `Err` says
    /// what is not.
    pub fn check(&self) -> Result<(), String> {
        if self.params.len() > 255 {
            return Err("more than 255 parameters".into());
        }
        for (i, p) in self.params.iter().enumerate() {
            declared(*p, false)?;
            if p.kind == TypeKind::Rest && (i + 1 != self.params.len() || p.flags != 0) {
                return Err("a rest parameter that is not the last, or is optional".into());
            }
        }
        declared(self.result, true)
    }
}

/// Whether `t` is a declared type of a parameter (`result` false) or a result.
fn declared(t: TypeDesc, result: bool) -> Result<(), String> {
    let kind_ok = code_of(t.kind).is_some()
        && match t.kind {
            TypeKind::Undefined => result,
            TypeKind::Rest => !result,
            _ => true,
        };
    if !kind_ok {
        return Err(format!("{:?} is no declared {}", t.kind, if result { "result" } else { "parameter" }));
    }
    if t.flags & !TypeDesc::OPTIONAL != 0 || (t.kind == TypeKind::Undefined && t.flags != 0) {
        return Err(format!("{:?} with the flags {:#x}", t.kind, t.flags));
    }
    match t.kind {
        TypeKind::View if t.elem >= ELEMS => Err(format!("a view of the element kind {}", t.elem)),
        TypeKind::View => Ok(()),
        _ if t.elem != 0 => Err(format!("{:?} with the element {}", t.kind, t.elem)),
        _ => Ok(()),
    }
}

/// The most bytes a bridge's or a function's name has.
pub const NAME_MAX: usize = 255;

impl Imports {
    /// Whether the table is one the compiler could make: bridges of distinct names (none empty,
    /// none past `NAME_MAX` bytes), each function of a bridge of the table, once, with a name and
    /// a signature a program can declare. `Err` says what is wrong.
    pub fn check(&self) -> Result<(), String> {
        let name_ok = |n: &str| !n.is_empty() && n.len() <= NAME_MAX;
        for (i, b) in self.bridges.iter().enumerate() {
            if !name_ok(&b.name) {
                return Err(format!("bridge {i} has no name, or one past {NAME_MAX} bytes"));
            }
            if self.bridges[..i].iter().any(|o| o.name == b.name) {
                return Err(format!("the bridge {} is named twice", b.name));
            }
        }
        for (i, f) in self.functions.iter().enumerate() {
            let Some(b) = self.bridges.get(f.bridge as usize) else { return Err(format!("import {i} names bridge {}, past the bridges", f.bridge)) };
            if !name_ok(&f.name) {
                return Err(format!("import {i} has no name, or one past {NAME_MAX} bytes"));
            }
            if self.functions[..i].iter().any(|o| o.bridge == f.bridge && o.name == f.name) {
                return Err(format!("{}.{} is imported twice", b.name, f.name));
            }
            if let Some(s) = &f.sig {
                s.check().map_err(|e| format!("{}.{}: {e}", b.name, f.name))?;
            }
        }
        Ok(())
    }

    /// The import of slot type `t`, if it is one's.
    pub fn of_slot(&self, t: SlotTy) -> Option<&Import> {
        match t {
            SlotTy::Host(i) => self.functions.get(i as usize),
            _ => None,
        }
    }

    /// `bridge.name` of import `i`.
    pub fn full_name(&self, i: usize) -> String {
        let f = &self.functions[i];
        format!("{}.{}", self.bridges[f.bridge as usize].name, f.name)
    }
}

/// A parameter's or a result's type as a program writes it.
fn type_name(t: TypeDesc) -> String {
    use TypeKind::*;
    const VIEWS: [&str; 11] =
        ["Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array", "Int32Array", "Uint32Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array"];
    let base = match t.kind {
        F64 => "f64".to_string(),
        F32 => "f32".into(),
        I32 => "i32".into(),
        U32 => "u32".into(),
        I16 => "i16".into(),
        U16 => "u16".into(),
        I8 => "i8".into(),
        U8 => "u8".into(),
        I64 => "i64".into(),
        U64 => "u64".into(),
        Bool => "boolean".into(),
        Str | String => "string".into(),
        View => VIEWS.get(t.elem as usize).unwrap_or(&"a typed array").to_string(),
        Callback => "function".into(),
        Rest => "...unknown[]".into(),
        Undefined => "void".into(),
        Value | Persistent | Host | Struct | Made | Array => "unknown".into(),
        Context => "context".into(),
    };
    if t.flags & TypeDesc::OPTIONAL != 0 { format!("{base}?") } else { base }
}

/// A signature as text: `(u32, Float32Array) -> void`.
fn describe(params: &[TypeDesc], result: TypeDesc) -> String {
    let p: Vec<String> = params.iter().map(|t| type_name(*t)).collect();
    format!("({}) -> {}", p.join(", "), type_name(result))
}

/// The arguments a host signature takes: its parameters but the context and `this`.
fn host_args(s: &Signature) -> Vec<TypeDesc> {
    s.params.iter().copied().filter(|t| t.kind != TypeKind::Context && t.flags & TypeDesc::THIS == 0).collect()
}

/// Whether the host's signature `host` is what the program declared (the module comment).
pub fn matches(decl: &ImportSig, host: &Signature) -> bool {
    let args = host_args(host);
    args.len() == decl.params.len()
        && decl.required() == host.required as usize
        && decl.params.iter().zip(&args).all(|(d, h)| class(*d).is_some() && class(*d) == class(*h) && d.flags & TypeDesc::OPTIONAL == h.flags & TypeDesc::OPTIONAL)
        && class(decl.result) == class(host.result)
        && decl.result.flags & TypeDesc::OPTIONAL == host.result.flags & TypeDesc::OPTIONAL
}

/// What keeps a program from linking to its host (`LinkProblem::kind`). The numbers are the C
/// API's (`TSUN_LINK_LEVEL`, ...).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum ProblemKind {
    /// The host's bridge is below the level the program needs, or the host has no such bridge
    /// where the program needs a level above 0.
    Level = 1,
    /// The bridge lacks a function the program requires.
    Missing = 2,
    /// The host's function declares another signature than the program's.
    Signature = 3,
    /// No link's: a bridge refused a function the host gave it (no native function, a name that
    /// is empty or too long).
    Refused = 4,
}

/// One problem of a link: a line of its error.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LinkProblem {
    pub kind: ProblemKind,
    /// The bridge (`gl` of `host:gl`).
    pub bridge: String,
    /// The function, by its name in the bridge; `None` for the bridge's own problem (`Level`).
    pub function: Option<String>,
    /// The line: `gl.setPosition: the host has no such function`.
    pub message: String,
}

/// Why a program does not link to its host (`Vm::link`): every problem, the bridges' first, then
/// the functions' in the order the program imports them. Its text is the error's: `the program
/// does not link to its host:` and a line per problem (a bridge's refusal, `Refused`, is its line
/// alone).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LinkError {
    pub problems: Vec<LinkProblem>,
}

impl core::fmt::Display for LinkError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.problems.iter().all(|p| p.kind == ProblemKind::Refused) {
            let lines: Vec<&str> = self.problems.iter().map(|p| p.message.as_str()).collect();
            return f.write_str(&lines.join("\n"));
        }
        f.write_str("the program does not link to its host:")?;
        for p in &self.problems {
            write!(f, "\n  {}", p.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for LinkError {}

/// A host's bridge in one context: its level and its functions by name (a count each).
#[derive(Default)]
pub(crate) struct HostBridge {
    level: u32,
    functions: HashMap<String, Value>,
}

impl HostBridge {
    fn release(self) {
        for (_, v) in self.functions {
            unsafe { crate::object::decref_if_heap(v) };
        }
    }
}

/// Every context's bridges.
#[derive(Default)]
pub(crate) struct Bridges(HashMap<(u32, String), HostBridge>);

impl Bridges {
    /// Releases a context's bridges (it is being freed), or every one (`None`: the VM is dropped).
    pub(crate) fn release(&mut self, context: Option<u32>) {
        let keys: Vec<(u32, String)> = self.0.keys().filter(|(c, _)| context.is_none_or(|x| x == *c)).cloned().collect();
        for k in keys {
            if let Some(b) = self.0.remove(&k) {
                b.release();
            }
        }
    }
}

/// Why a host's function cannot go into a bridge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BridgeError {
    /// It is no native function (a JS function, a bound one, no function at all).
    NotNative,
    /// The bridge's or the function's name is empty or longer than `NAME_MAX` bytes.
    BadName,
}

impl core::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            BridgeError::NotNative => "a bridge's function is a native function of the host's",
            BridgeError::BadName => "a bridge's and a function's names are 1 to 255 bytes",
        })
    }
}

impl Vm {
    /// Sets the level of the host's bridge `bridge` in `context` (made when it is not there yet).
    pub fn bridge_level(&mut self, context: u32, bridge: &str, level: u32) -> Result<(), BridgeError> {
        if bridge.is_empty() || bridge.len() > NAME_MAX {
            return Err(BridgeError::BadName);
        }
        self.bridges.0.entry((context, bridge.to_string())).or_default().level = level;
        Ok(())
    }

    /// The level of the host's bridge `bridge` in `context`, if it has one.
    pub fn bridge_level_of(&self, context: u32, bridge: &str) -> Option<u32> {
        self.bridges.0.get(&(context, bridge.to_string())).map(|b| b.level)
    }

    /// Puts the native function `f` (borrowed: the bridge takes a count) into the host's bridge
    /// `bridge` of `context` as `name` (the bridge made at level 0 when it is not there yet), in
    /// place of what had that name. Modules loaded from now on link their imports of it to `f`;
    /// one loaded before keeps what it linked.
    pub fn bridge_set(&mut self, context: u32, bridge: &str, name: &str, f: Value) -> Result<(), BridgeError> {
        if bridge.is_empty() || bridge.len() > NAME_MAX || name.is_empty() || name.len() > NAME_MAX {
            return Err(BridgeError::BadName);
        }
        if !(f.is_object() && unsafe { (*f.ptr::<crate::object::Header>()).kind } == crate::object::KIND_NATIVE) {
            return Err(BridgeError::NotNative);
        }
        unsafe { crate::object::incref(f) };
        let old = self.bridges.0.entry((context, bridge.to_string())).or_default().functions.insert(name.to_string(), f);
        if let Some(old) = old {
            unsafe { crate::object::decref_if_heap(old) };
        }
        Ok(())
    }

    /// The function `name` of the host's bridge `bridge` in `context` (borrowed), if it has one.
    pub fn bridge_get(&self, context: u32, bridge: &str, name: &str) -> Option<Value> {
        self.bridges.0.get(&(context, bridge.to_string()))?.functions.get(name).copied()
    }

    /// `link` for a host that asks before it runs a module: the words of what each import's slot
    /// would hold (a count each, the caller's to release), or every problem.
    pub fn link_values(&self, imports: &Imports, context: u32) -> Result<Vec<u64>, LinkError> {
        self.link(imports, context, false).map(|v| v.into_iter().map(|x| x.0).collect())
    }

    /// The link of a module's imports in `context` (`Vm::load`): every problem, or what each
    /// import's slot holds (a count each: the function's, or undefined), by import. `lenient`: a
    /// missing function, a mismatch and a low level are no problem (the slot holds undefined or
    /// the function as it is), for a tool that loads a module without running it.
    pub(crate) fn link(&self, imports: &Imports, context: u32, lenient: bool) -> Result<Vec<Value>, LinkError> {
        let mut problems = Vec::new();
        for b in &imports.bridges {
            let message = match self.bridge_level_of(context, &b.name) {
                Some(l) if l >= b.level => continue,
                Some(l) => format!("{}: level {} needed, the host has {l}", b.name, b.level),
                None if b.level > 0 => format!("{}: level {} needed, the host has no such bridge", b.name, b.level),
                None => continue,
            };
            problems.push(LinkProblem { kind: ProblemKind::Level, bridge: b.name.clone(), function: None, message });
        }
        let mut out = Vec::with_capacity(imports.functions.len());
        for (i, f) in imports.functions.iter().enumerate() {
            let name = imports.full_name(i);
            let bridge = &imports.bridges[f.bridge as usize].name;
            let problem = |kind, message| LinkProblem { kind, bridge: bridge.clone(), function: Some(f.name.clone()), message };
            let found = self.bridge_get(context, bridge, &f.name);
            let Some(v) = found else {
                if !f.optional {
                    problems.push(problem(ProblemKind::Missing, format!("{name}: the host has no such function")));
                }
                out.push(Value::UNDEFINED);
                continue;
            };
            if let Some(decl) = &f.sig {
                // SAFETY: a bridge holds native functions only (`bridge_set`), alive while it does.
                let host = unsafe { (*v.ptr::<crate::object::Native>()).host };
                let sig = if host.is_null() { core::ptr::null() } else { unsafe { (*host).signature } };
                // A function of no signature takes any declaration: it converts its arguments
                // itself, and a typed call checks its result (`op_calli`). One that declares a
                // signature is held to it: its fast and raw entries take what it declares.
                if !sig.is_null() {
                    // SAFETY: a host function's signature lives as long as the function.
                    let sig = unsafe { &*sig };
                    // A function the declaration does not fit is never called through the slot:
                    // the program's typed calls trust the declaration.
                    if !matches(decl, sig) {
                        let message = format!("{name}: declared {}, the host has {}", describe(&decl.params, decl.result), describe(&host_args(sig), sig.result));
                        problems.push(problem(ProblemKind::Signature, message));
                        out.push(Value::UNDEFINED);
                        continue;
                    }
                }
            }
            unsafe { crate::object::incref(v) };
            out.push(v);
        }
        if problems.is_empty() || lenient {
            return Ok(out);
        }
        for v in out {
            unsafe { crate::object::decref_if_heap(v) };
        }
        Err(LinkError { problems })
    }
}
