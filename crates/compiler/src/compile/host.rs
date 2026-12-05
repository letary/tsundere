//! Host imports (docs/host-imports.md): `import { setPosition, getLayer as layer } from
//! "host:gl"`. The specifier `host:<bridge>` names no file: each name imported is a host's function
//! of that bridge, linked when the module is loaded (`tsundere_core::imports`), and the binding is a
//! module slot of type `SlotTy::Host` that nothing writes (a constant). Only named imports; any
//! other module specifier stays the compile error it is (a bundler resolves those first).
//!
//! What the program declares of each function comes from the bundler (`HostImports`, through the
//! compile API) or, without one, from an ambient module in the same source:
//!
//! ```ts
//! declare module "host:gl" {
//!   type Level = 3;                                        // the least level of the bridge
//!   function setPosition(id: u32, x: f32, y: f32, z: f32): void;
//!   const getLayer: ((id: u32) => u32) | undefined;        // optional: the host may lack it
//! }
//! ```
//!
//! A declaration's types are read as the host's (`host_type`): the number aliases (`f64`,
//! `number`, `f32`, `i32`, `u32`, `i16`, `u16`, `i8`, `u8`, `i64`, `u64`), `boolean`, `string`, a
//! typed array's class, a function type; `void` / `undefined` as a result; anything else a value
//! the program does not describe. A union with `undefined` or `null` makes a parameter optional
//! (as `x?:` does) or a result one that may be null.
//!
//! A call `f(a, b)` of an import whose declared signature is a typed call's
//! (`ImportSig::typed`: numbers and booleans in, a number, a boolean or nothing out), with exactly
//! its arguments, each number argument typed (an `f64` / `i32` expression or a literal), is
//! `CallI`: the arguments in typed registers (an `i32` widened for a double's parameter, an `f64`
//! cut by ToInt32 for an integer's, which is the host's own conversion), the result typed. Any
//! other call is the call of the slot's value (`GetMod`, `Call`): the host converts its arguments
//! itself, with its order, its `valueOf` calls and its messages, exactly as a call of the same
//! function taken from an object.

use std::collections::HashMap;

use swc_common::{Span, Spanned};
use swc_ecma_ast::*;
use tsundere_core::host::{TypeDesc, TypeKind};
use tsundere_core::imports::{Bridge, Import, ImportSig, Imports, Rep, calli_mode};
use tsundere_core::opcode::{Op, enc_abc, enc_abx};
use tsundere_core::Value;

use super::expr::unparen;
use super::scope::{Binding, Kind};
use super::typed::{ETy, Ty, int_lit};
use super::{Compiler, R};

/// The element kind of a typed array a host's parameter or result is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum HostElem {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

impl HostElem {
    /// The typed array whose global constructor is called `name`.
    pub fn of_name(name: &str) -> Option<HostElem> {
        use HostElem::*;
        Some(match name {
            "Int8Array" => Int8,
            "Uint8Array" => Uint8,
            "Uint8ClampedArray" => Uint8Clamped,
            "Int16Array" => Int16,
            "Uint16Array" => Uint16,
            "Int32Array" => Int32,
            "Uint32Array" => Uint32,
            "Float32Array" => Float32,
            "Float64Array" => Float64,
            "BigInt64Array" => BigInt64,
            "BigUint64Array" => BigUint64,
            _ => return None,
        })
    }
}

/// The type of a host function's parameter or result as a program declares it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum HostType {
    F64,
    F32,
    I32,
    U32,
    I16,
    U16,
    I8,
    U8,
    I64,
    U64,
    Bool,
    String,
    /// A typed array of the element kind (`Float32Array`).
    TypedArray(HostElem),
    /// A function: a callback the host calls or keeps.
    Function,
    /// Any other value: an object, an instance of a host class, a struct, `unknown`.
    Value,
    /// The arguments from here on (the last parameter only).
    Rest,
    /// A result only: nothing (`void`).
    Void,
}

impl HostType {
    /// The host's type for it (`tsundere_core::host::TypeDesc`), flagged optional or not.
    pub fn desc(self, optional: bool) -> TypeDesc {
        use HostType::*;
        let (kind, elem) = match self {
            F64 => (TypeKind::F64, 0),
            F32 => (TypeKind::F32, 0),
            I32 => (TypeKind::I32, 0),
            U32 => (TypeKind::U32, 0),
            I16 => (TypeKind::I16, 0),
            U16 => (TypeKind::U16, 0),
            I8 => (TypeKind::I8, 0),
            U8 => (TypeKind::U8, 0),
            I64 => (TypeKind::I64, 0),
            U64 => (TypeKind::U64, 0),
            Bool => (TypeKind::Bool, 0),
            String => (TypeKind::String, 0),
            TypedArray(e) => (TypeKind::View, e as u8),
            Function => (TypeKind::Callback, 0),
            Value => (TypeKind::Value, 0),
            Rest => (TypeKind::Rest, 0),
            Void => (TypeKind::Undefined, 0),
        };
        TypeDesc { kind, elem, flags: if optional { TypeDesc::OPTIONAL } else { 0 } }
    }
}

/// A parameter or a result: its type, and whether it may be missing, undefined or null (a
/// parameter `x?: T`, `x: T | undefined`) or null (a result `T | null`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct HostParam {
    pub ty: HostType,
    pub optional: bool,
}

/// A host function's signature as a program declares it.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct HostSignature {
    pub params: Vec<HostParam>,
    pub result: HostParam,
}

impl HostSignature {
    /// The table's signature (`tsundere_core::imports::ImportSig`).
    pub fn to_import(&self) -> ImportSig {
        ImportSig { params: self.params.iter().map(|p| p.ty.desc(p.optional)).collect(), result: self.result.ty.desc(self.result.optional) }
    }
}

/// What a program declares of one host function.
#[derive(Clone, PartialEq, Eq, Debug, Default, Hash)]
pub struct HostFunction {
    /// Its signature, when declared (none: only that it exists is checked at the link).
    pub signature: Option<HostSignature>,
    /// The host may lack it: the program tests it before it calls it (`if (f) f()`), and the
    /// binding is undefined where it is missing.
    pub optional: bool,
}

/// What a bundler declares of a program's host imports (docs/host-imports.md): each function it
/// may import, by bridge and name, and the least level of each bridge it needs. A function the
/// program imports that is not here is required and declares no signature.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct HostImports {
    /// By bridge (`gl` of `host:gl`), then by the function's name in it.
    pub functions: HashMap<String, HashMap<String, HostFunction>>,
    /// The least level of each bridge the program needs (`gl` → 3). A bridge named here is in the
    /// file whether or not the program imports from it.
    pub levels: HashMap<String, u32>,
}

impl HostImports {
    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        self.functions.is_empty() && self.levels.is_empty()
    }
}

/// The bridge an import's specifier names (`host:gl` → `gl`), or none for another specifier.
pub(super) fn host_bridge(src: &Str) -> Option<String> {
    src.value.as_str()?.strip_prefix("host:").map(str::to_string)
}

/// The type of a declaration: its host type and whether a union made it optional (`T |
/// undefined`, `T | null`).
fn host_type(t: &TsType, result: bool) -> (HostType, bool) {
    match t {
        TsType::TsKeywordType(k) => (
            match k.kind {
                TsKeywordTypeKind::TsNumberKeyword => HostType::F64,
                TsKeywordTypeKind::TsBooleanKeyword => HostType::Bool,
                TsKeywordTypeKind::TsStringKeyword => HostType::String,
                TsKeywordTypeKind::TsVoidKeyword | TsKeywordTypeKind::TsUndefinedKeyword if result => HostType::Void,
                _ => HostType::Value,
            },
            false,
        ),
        TsType::TsTypeRef(r) if r.type_params.is_none() => {
            let TsEntityName::Ident(id) = &r.type_name else { return (HostType::Value, false) };
            let ty = match id.sym.as_str() {
                "f64" => HostType::F64,
                "f32" => HostType::F32,
                "i32" => HostType::I32,
                "u32" => HostType::U32,
                "i16" => HostType::I16,
                "u16" => HostType::U16,
                "i8" => HostType::I8,
                "u8" => HostType::U8,
                "i64" => HostType::I64,
                "u64" => HostType::U64,
                name => HostElem::of_name(name).map_or(HostType::Value, HostType::TypedArray),
            };
            (ty, false)
        }
        TsType::TsFnOrConstructorType(TsFnOrConstructorType::TsFnType(_)) => (HostType::Function, false),
        TsType::TsParenthesizedType(p) => host_type(&p.type_ann, result),
        TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(u)) => {
            let nil = |t: &TsType| {
                matches!(t, TsType::TsKeywordType(k) if matches!(k.kind, TsKeywordTypeKind::TsUndefinedKeyword | TsKeywordTypeKind::TsNullKeyword | TsKeywordTypeKind::TsVoidKeyword))
            };
            let rest: Vec<&TsType> = u.types.iter().map(|t| &**t).filter(|t| !nil(t)).collect();
            let optional = rest.len() < u.types.len();
            match rest.as_slice() {
                [one] => (host_type(one, result).0, optional),
                _ => (HostType::Value, optional),
            }
        }
        _ => (HostType::Value, false),
    }
}

/// A declared parameter: its type (`x?: T` optional too), or the rest.
fn host_param(p: &Pat) -> HostParam {
    match p {
        Pat::Ident(id) => {
            let (ty, opt) = id.type_ann.as_deref().map_or((HostType::Value, false), |a| host_type(&a.type_ann, false));
            HostParam { ty, optional: opt || id.id.optional }
        }
        Pat::Rest(_) => HostParam { ty: HostType::Rest, optional: false },
        _ => HostParam { ty: HostType::Value, optional: false },
    }
}

fn result_of(ann: Option<&TsTypeAnn>) -> HostParam {
    let (ty, optional) = ann.map_or((HostType::Value, false), |a| host_type(&a.type_ann, true));
    HostParam { ty, optional }
}

/// A function type's signature (`(id: u32) => f64`).
fn fn_type_sig(f: &TsFnType) -> HostSignature {
    let params = f
        .params
        .iter()
        .map(|p| match p {
            TsFnParam::Ident(id) => host_param(&Pat::Ident(id.clone())),
            TsFnParam::Rest(_) => HostParam { ty: HostType::Rest, optional: false },
            _ => HostParam { ty: HostType::Value, optional: false },
        })
        .collect();
    HostSignature { params, result: result_of(Some(&f.type_ann)) }
}

/// The function type a constant is declared with (`const f: ((x: f64) => f64) | undefined`), and
/// whether a union with `undefined` makes it optional.
fn const_fn_type(t: &TsType) -> Option<(HostSignature, bool)> {
    match t {
        TsType::TsFnOrConstructorType(TsFnOrConstructorType::TsFnType(f)) => Some((fn_type_sig(f), false)),
        TsType::TsParenthesizedType(p) => const_fn_type(&p.type_ann),
        TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(u)) => {
            let nil = |t: &TsType| matches!(t, TsType::TsKeywordType(k) if matches!(k.kind, TsKeywordTypeKind::TsUndefinedKeyword | TsKeywordTypeKind::TsNullKeyword));
            let rest: Vec<&TsType> = u.types.iter().map(|t| &**t).filter(|t| !nil(t)).collect();
            match rest.as_slice() {
                [one] => const_fn_type(one).map(|(s, _)| (s, rest.len() < u.types.len())),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The ambient modules of a source (`declare module "host:<bridge>" { ... }`): what each declares
/// of its functions and its level. A function declared twice is an error.
pub(super) fn ambient(c: &Compiler, module: &swc_ecma_ast::Module) -> R<HostImports> {
    let mut out = HostImports::default();
    for item in &module.body {
        let ModuleItem::Stmt(Stmt::Decl(Decl::TsModule(m))) = item else { continue };
        let TsModuleName::Str(name) = &m.id else { continue };
        let Some(bridge) = host_bridge(name) else { continue };
        let Some(TsNamespaceBody::TsModuleBlock(block)) = &m.body else { continue };
        let fns = out.functions.entry(bridge.clone()).or_default();
        for item in &block.body {
            let decl = match item {
                ModuleItem::Stmt(Stmt::Decl(d)) => d,
                ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(e)) => &e.decl,
                _ => continue,
            };
            let mut add = |name: &str, f: HostFunction, span: Span| -> R<()> {
                if fns.insert(name.to_string(), f).is_some() {
                    return Err(c.err(span, &format!("`{name}` of the host's bridge `{bridge}` is declared twice")));
                }
                Ok(())
            };
            match decl {
                Decl::Fn(f) => {
                    let params = f.function.params.iter().map(|p| host_param(&p.pat)).collect();
                    let sig = HostSignature { params, result: result_of(f.function.return_type.as_deref()) };
                    add(f.ident.sym.as_str(), HostFunction { signature: Some(sig), optional: false }, f.ident.span)?;
                }
                Decl::Var(v) => {
                    for d in &v.decls {
                        let Pat::Ident(id) = &d.name else { continue };
                        let declared = id.type_ann.as_deref().and_then(|a| const_fn_type(&a.type_ann));
                        let (signature, optional) = match declared {
                            Some((s, opt)) => (Some(s), opt),
                            None => (None, false),
                        };
                        add(id.id.sym.as_str(), HostFunction { signature, optional }, id.id.span)?;
                    }
                }
                Decl::TsTypeAlias(t) if t.id.sym == "Level" => {
                    let TsType::TsLitType(TsLitType { lit: TsLit::Number(n), .. }) = &*t.type_ann else {
                        return Err(c.err(t.span, "a bridge's `Level` is a number: `type Level = 3`"));
                    };
                    if n.value < 0.0 || n.value.fract() != 0.0 || n.value > u32::MAX as f64 {
                        return Err(c.err(t.span, "a bridge's `Level` is a whole number from 0 to 2^32 - 1"));
                    }
                    out.levels.insert(bridge.clone(), n.value as u32);
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

/// Whether a statement is an ambient module of a bridge (which the compile takes as data).
pub(super) fn is_host_module(s: &Stmt) -> bool {
    matches!(s, Stmt::Decl(Decl::TsModule(m)) if matches!(&m.id, TsModuleName::Str(n) if host_bridge(n).is_some()))
}

/// An import of the module being compiled: its index in the table, and how a typed call passes
/// its arguments and holds its result (`ImportSig::typed`), when it is one's.
#[derive(Clone)]
pub(super) struct HostSlot {
    pub(super) import: usize,
    pub(super) typed: Option<(Vec<Rep>, Rep)>,
}

impl Compiler {
    /// Declares the module's host imports (`import { a, b as c } from "host:gl"`): a slot each,
    /// constant, of type `SlotTy::Host`, and the table (`self.imports`) with what the bundler or
    /// the ambient modules declare of each (`host`). `decls` are the module's import declarations
    /// of `host:` specifiers.
    pub(super) fn host_imports(&mut self, decls: &[&ImportDecl], host: &HostImports) -> R<()> {
        let mut bridges: Vec<String> = Vec::new();
        let bridge_of = |bridges: &mut Vec<String>, b: &str| match bridges.iter().position(|x| x == b) {
            Some(i) => i,
            None => {
                bridges.push(b.to_string());
                bridges.len() - 1
            }
        };
        for d in decls {
            if d.type_only {
                continue;
            }
            let bridge = host_bridge(&d.src).unwrap_or_default();
            if bridge.is_empty() || bridge.len() > tsundere_core::imports::NAME_MAX {
                return Err(self.err(d.src.span, "a host's bridge is named by 1 to 255 bytes: `host:gl`"));
            }
            for s in &d.specifiers {
                let n = match s {
                    ImportSpecifier::Named(n) if n.is_type_only => continue,
                    ImportSpecifier::Named(n) => n,
                    ImportSpecifier::Default(x) => return Err(self.err(x.span, "a host's functions are imported by name: `import { f } from \"host:gl\"`")),
                    ImportSpecifier::Namespace(x) => return Err(self.err(x.span, "a host's functions are imported by name: `import { f } from \"host:gl\"`")),
                };
                let name = match &n.imported {
                    Some(ModuleExportName::Ident(i)) => i.sym.to_string(),
                    Some(ModuleExportName::Str(s)) => match s.value.as_str() {
                        Some(t) => t.to_string(),
                        None => return Err(self.err(s.span, "a host function's name is not valid text")),
                    },
                    None => n.local.sym.to_string(),
                };
                if name.is_empty() || name.len() > tsundere_core::imports::NAME_MAX {
                    return Err(self.err(n.span, "a host function is named by 1 to 255 bytes"));
                }
                let b = bridge_of(&mut bridges, &bridge) as u32;
                let local = n.local.sym.as_str();
                // The same function under two names: one import, one slot, two names of it.
                if let Some(i) = self.imports.functions.iter().position(|f| f.bridge == b && f.name == name) {
                    let slot = self.host_slots.iter().find(|(_, h)| h.import == i).map(|(s, _)| *s).expect("an import's slot");
                    self.alias_slot(local, slot, n.local.span)?;
                    continue;
                }
                let decl = host.functions.get(&bridge).and_then(|f| f.get(&name)).cloned().unwrap_or_default();
                let sig = decl.signature.as_ref().map(HostSignature::to_import);
                if let Some(s) = &sig
                    && let Err(e) = s.check()
                {
                    return Err(self.err(n.span, &format!("{bridge}.{name}: {e}")));
                }
                let typed = sig.as_ref().and_then(|s| s.typed());
                self.imports.functions.push(Import { bridge: b, name, sig, optional: decl.optional });
                let i = self.imports.functions.len() - 1;
                if i > u16::MAX as usize {
                    return Err(self.err(n.span, "more than 65536 host imports"));
                }
                let Binding::Slot(slot) = self.declare(local, Ty::Dyn, Kind::Const, false, n.local.span)? else {
                    unreachable!("a module's top-level binding is a slot")
                };
                self.set_ready(local);
                self.slot_types.insert(slot, tsundere_core::SlotTy::Host(i as u16));
                self.host_slots.insert(slot, HostSlot { import: i, typed });
            }
        }
        // The levels of every bridge the bundler names, the imported ones first.
        let mut named: Vec<&String> = host.levels.keys().filter(|b| !bridges.contains(b)).collect();
        named.sort();
        let named: Vec<String> = named.into_iter().cloned().collect();
        for b in named {
            if b.is_empty() || b.len() > tsundere_core::imports::NAME_MAX {
                return Err(format!("a host's bridge is named by 1 to 255 bytes, not {b:?}"));
            }
            bridges.push(b);
        }
        self.imports.bridges = bridges.into_iter().map(|name| Bridge { level: host.levels.get(&name).copied().unwrap_or(0), name }).collect();
        Ok(())
    }

    /// The import a call's callee is, when it is a host import's binding (not shadowed).
    pub(super) fn host_callee(&self, c: &CallExpr) -> Option<(usize, &HostSlot)> {
        let Callee::Expr(callee) = &c.callee else { return None };
        let Expr::Ident(id) = unparen(callee) else { return None };
        match self.find(id.sym.as_str())?.0.b {
            Binding::Slot(s) => self.host_slots.get(&s).map(|h| (s, h)),
            _ => None,
        }
    }

    /// The typed call a call is (`CallI`), when it is one: its import's slot, how it passes each
    /// argument and holds its result. A call with exactly the declared arguments, no spread, each
    /// number argument typed (`ety`).
    pub(super) fn host_typed_call(&self, c: &CallExpr) -> Option<(usize, Vec<Rep>, Rep)> {
        let (slot, h) = self.host_callee(c)?;
        let (args, result) = h.typed.as_ref()?;
        if c.args.len() != args.len() || c.args.iter().any(|a| a.spread.is_some()) {
            return None;
        }
        for (a, rep) in c.args.iter().zip(args) {
            if *rep != Rep::Value && self.ety(&a.expr) == ETy::Dyn {
                return None;
            }
        }
        Some((slot, args.clone(), *result))
    }

    /// The type of a typed call's result (`ety`).
    pub(super) fn host_call_ty(&self, c: &CallExpr) -> Option<Ty> {
        let (_, _, r) = self.host_typed_call(c)?;
        Some(match r {
            Rep::F64 => Ty::F64,
            Rep::I32 => Ty::I32,
            Rep::Value => Ty::Dyn,
        })
    }

    /// A typed call (`host_typed_call`) into `dst` (or nowhere): the window's arguments in their
    /// representations, then `CallI`.
    pub(super) fn host_call(&mut self, c: &CallExpr, slot: usize, args: Vec<Rep>, result: Rep, dst: Option<usize>) -> R<()> {
        let m = self.mark();
        let n = c.args.len();
        let w = self.window(n, dst, c.span)?;
        let fname = match &c.callee {
            Callee::Expr(e) => match unparen(e) {
                Expr::Ident(id) => id.sym.to_string(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        for (j, (a, rep)) in c.args.iter().zip(&args).enumerate() {
            let r = w + 4 + j;
            let place = format!("argument {} of `{fname}`", j + 1);
            match rep {
                Rep::Value => self.expr_to(&a.expr, r)?,
                Rep::F64 => self.texpr_to(&a.expr, r, Ty::F64, &place, &[])?,
                Rep::I32 => match self.ety(&a.expr) {
                    // ToInt32 of a constant, as the host would take it.
                    ETy::Lit(x) if int_lit(x).is_none() => self.load_val(r, Value::int(tsundere_core::number::to_int32(x)))?,
                    ETy::F64 => {
                        let mm = self.mark();
                        let t = self.alloc(1, a.expr.span())?;
                        self.texpr_to(&a.expr, t, Ty::F64, &place, &[])?;
                        self.emit(enc_abc(Op::ToI32, r as u32, t as u32, 0));
                        self.release(mm);
                    }
                    _ => self.texpr_to(&a.expr, r, Ty::I32, &place, &[])?,
                },
            }
        }
        let bx = self.bx(slot, "more than 65536 module slots")?;
        self.emit(enc_abx(Op::CallI, w as u32, bx));
        // A result nobody reads stays the value the host made: no conversion.
        self.emit(calli_mode(n, if dst.is_some() { result } else { Rep::Value }));
        if let Some(d) = dst {
            self.mov(d, w);
        }
        self.release(m);
        Ok(())
    }

    /// A second name of the import in `slot` (`import { f, f as g }`): a constant of the same slot.
    fn alias_slot(&mut self, name: &str, slot: usize, span: Span) -> R<()> {
        if self.find(name).is_some_and(|(l, _)| l.kind != Kind::Global) {
            return Err(self.err(span, &format!("`{name}` is declared twice in one scope")));
        }
        let f = self.fns.last_mut().unwrap();
        f.scopes[0].push(super::scope::Local {
            name: name.to_string(),
            b: Binding::Slot(slot),
            ty: Ty::Dyn,
            ready: true,
            kind: Kind::Const,
            from: None,
            pred: Default::default(),
            inf: Default::default(),
            class_of: None,
        });
        Ok(())
    }

    /// The table of the module compiled (`Module::with_imports`).
    pub(super) fn take_imports(&mut self) -> Imports {
        core::mem::take(&mut self.imports)
    }
}
