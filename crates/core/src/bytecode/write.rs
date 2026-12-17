//! Writing a module as a file: the tables (strings, constants, shapes), each function's code
//! with what it names made positions in them, the debug section.

use super::*;

// ---------------------------------------------------------------------------------------------
// Writing.

#[derive(Default)]
pub(super) struct Out {
    pub(super) b: Vec<u8>,
}

impl Out {
    pub(super) fn u8(&mut self, v: u8) {
        self.b.push(v);
    }

    /// A varint.
    pub(super) fn n(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.b.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.b.push(v as u8);
    }

    pub(super) fn len(&mut self, n: usize) {
        self.n(n as u64);
    }

    pub(super) fn z(&mut self, v: i64) {
        self.n(zig(v));
    }

    pub(super) fn f64(&mut self, bits: u64) {
        self.b.extend_from_slice(&bits.to_le_bytes());
    }

    /// A name of the host section: its length, then its UTF-8 bytes.
    pub(super) fn name(&mut self, s: &str) {
        self.len(s.len());
        self.b.extend_from_slice(s.as_bytes());
    }

    /// A declared type (`imports::DECLARED`): its code, a view's element, its flags.
    pub(super) fn declared(&mut self, t: crate::host::TypeDesc) {
        self.u8(crate::imports::code_of(t.kind).expect("a declared type"));
        if t.kind == crate::host::TypeKind::View {
            self.u8(t.elem);
        }
        self.u8(t.flags);
    }
}

/// The host section (the module comment): the bridges and the imports, self-contained.
pub(super) fn host_section(imports: &crate::imports::Imports) -> Out {
    let mut o = Out::default();
    o.len(imports.bridges.len());
    for b in &imports.bridges {
        o.name(&b.name);
        o.n(b.level as u64);
    }
    o.len(imports.functions.len());
    for f in &imports.functions {
        o.n(f.bridge as u64);
        o.name(&f.name);
        o.u8(f.optional as u8 | (f.sig.is_some() as u8) << 1);
        if let Some(s) = &f.sig {
            o.len(s.params.len());
            for p in &s.params {
                o.declared(*p);
            }
            o.declared(s.result);
        }
    }
    o
}

/// A constant of the file: a number's bits, a string's text, or a BigInt's decimal text.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Konst {
    Num(u64),
    Str(u32),
    Big(u32),
}

/// An object literal's shape as the file has it: its inline slots, its keys' texts and, for a
/// typed literal's, its slots' kinds.
pub(super) type LiteralShape = (u32, Vec<u32>, Option<Box<[Ty]>>);

/// The file's tables while it is written, each item once, and how many times each is named.
#[derive(Default)]
pub(super) struct Tables {
    pub(super) texts: Vec<Vec<u16>>,
    pub(super) text_ix: HashMap<Vec<u16>, u32>,
    pub(super) text_uses: Vec<u32>,
    pub(super) of_atom: HashMap<u32, u32>,
    pub(super) shapes: Vec<LiteralShape>,
    /// Each shape's address, by its index.
    pub(super) shape_at: Vec<usize>,
    pub(super) shape_ix: HashMap<usize, u32>,
    pub(super) shape_uses: Vec<u32>,
    pub(super) consts: Vec<Konst>,
    pub(super) const_ix: HashMap<Konst, u32>,
    pub(super) const_uses: Vec<u32>,
}

/// The order of a table's items in the file: the 128 named most (the indices a varint holds in
/// a byte), the most named first, then the rest in the order they were first named in. Sorting
/// the rest as well gains no byte, and loses some under a compressor: items first named together
/// (a class's names) stay together.
pub(super) fn by_uses(uses: &[u32]) -> Vec<usize> {
    const ONE_BYTE: usize = 128;
    let mut order: Vec<usize> = (0..uses.len()).collect();
    // Stable: the first named first among equals.
    order.sort_by_key(|i| core::cmp::Reverse(uses[*i]));
    if order.len() > ONE_BYTE {
        order[ONE_BYTE..].sort();
    }
    order
}

impl Tables {
    pub(super) fn text(&mut self, units: Vec<u16>) -> u32 {
        let i = match self.text_ix.get(&units) {
            Some(i) => *i,
            None => {
                let i = self.texts.len() as u32;
                self.texts.push(units.clone());
                self.text_ix.insert(units, i);
                self.text_uses.push(0);
                i
            }
        };
        self.text_uses[i as usize] += 1;
        i
    }

    pub(super) fn atom(&mut self, atom: u32) -> u32 {
        if let Some(&i) = self.of_atom.get(&atom) {
            self.text_uses[i as usize] += 1;
            return i;
        }
        let i = self.text(crate::string::wtf8_to_units(rt::atom_wtf8(atom)));
        self.of_atom.insert(atom, i);
        i
    }

    pub(super) fn name(&mut self, s: &str) -> u32 {
        self.text(s.encode_utf16().collect())
    }

    pub(super) fn konst(&mut self, k: Konst) -> u32 {
        let i = *self.const_ix.entry(k).or_insert_with(|| {
            self.consts.push(k);
            self.const_uses.push(0);
            self.consts.len() as u32 - 1
        });
        self.const_uses[i as usize] += 1;
        i
    }

    /// The index of an object literal's shape (the address `NewObj` holds).
    pub(super) fn shape(&mut self, s: usize) -> u32 {
        let i = match self.shape_ix.get(&s) {
            Some(i) => *i,
            None => {
                let shape = s as *const rt::Shape;
                // SAFETY: the verifier saw that it is a literal's shape, which lives for good.
                let (cap, keys, kinds) = unsafe { ((*shape).inline_cap, (*shape).keys.clone(), (*shape).kinds.clone()) };
                let keys = keys.iter().map(|k| self.atom(*k)).collect();
                self.shapes.push((cap, keys, kinds));
                self.shape_at.push(s);
                self.shape_uses.push(0);
                self.shape_ix.insert(s, self.shapes.len() as u32 - 1);
                self.shapes.len() as u32 - 1
            }
        };
        self.shape_uses[i as usize] += 1;
        i
    }

    /// The same items in the order `by_uses` gives each table: an index is a varint, so the
    /// ones a file names most take a byte.
    pub(super) fn by_use(&self) -> Tables {
        let mut t = Tables::default();
        let mut text_of = vec![0u32; self.texts.len()];
        for (n, i) in by_uses(&self.text_uses).into_iter().enumerate() {
            text_of[i] = n as u32;
            t.texts.push(self.texts[i].clone());
            t.text_ix.insert(self.texts[i].clone(), n as u32);
        }
        t.text_uses = vec![0; t.texts.len()];
        t.of_atom = self.of_atom.iter().map(|(atom, i)| (*atom, text_of[*i as usize])).collect();
        for (n, i) in by_uses(&self.shape_uses).into_iter().enumerate() {
            let (cap, keys, kinds) = &self.shapes[i];
            t.shapes.push((*cap, keys.iter().map(|k| text_of[*k as usize]).collect(), kinds.clone()));
            t.shape_at.push(self.shape_at[i]);
            t.shape_ix.insert(self.shape_at[i], n as u32);
        }
        t.shape_uses = vec![0; t.shapes.len()];
        for (n, i) in by_uses(&self.const_uses).into_iter().enumerate() {
            let k = match self.consts[i] {
                Konst::Str(text) => Konst::Str(text_of[text as usize]),
                Konst::Big(text) => Konst::Big(text_of[text as usize]),
                k => k,
            };
            t.consts.push(k);
            t.const_ix.insert(k, n as u32);
        }
        t.const_uses = vec![0; t.consts.len()];
        t
    }
}

/// The instructions of the file as they are written: the three streams.
#[derive(Default)]
pub(super) struct Code {
    pub(super) ops: Out,
    pub(super) bytes: Out,
    pub(super) nums: Out,
}

pub(super) fn ty_byte(t: Ty) -> u8 {
    match t {
        Ty::Dyn => 0,
        Ty::F64 => 1,
        Ty::I32 => 2,
    }
}

/// The primitive's number (`Value::prim`'s), for a value that is one.
pub(super) fn prim_index(v: Value) -> Option<u64> {
    (0..4).find(|i| Value::prim(*i as u32) == v)
}

/// A template's value in form 0.
pub(super) fn element(o: &mut Out, v: Value) {
    if v.is_int() {
        o.n(zig(v.as_int() as i64) << 2);
    } else if v.is_double() {
        match decimal(v.as_double()) {
            Some((m, e)) => {
                o.n(zig(m) << 2 | 1);
                o.u8(e);
            }
            None => {
                o.n(2);
                o.f64(v.bits());
            }
        }
    } else {
        // The verifier saw that a template holds numbers and primitives only.
        o.n(prim_index(v).expect("a template's primitive") << 2 | 3);
    }
}

/// A template: its values in the shortest of the three forms.
pub(super) fn template(o: &mut Out, values: &[Value]) {
    o.len(values.len());
    let mut best = Out::default();
    best.u8(0);
    for v in values {
        element(&mut best, *v);
    }
    if let Some((e, ms)) = at_one_exponent(values) {
        for delta in [false, true] {
            let mut t = Out::default();
            t.u8(1 + delta as u8);
            t.u8(e);
            let mut before = 0;
            for m in &ms {
                t.z(if delta { m - before } else { *m });
                before = *m;
            }
            if t.b.len() < best.b.len() {
                best = t;
            }
        }
    }
    o.b.extend_from_slice(&best.b);
}

/// The instruction `w` (its words, the instruction first) of function `func`, which has
/// `nregs` registers, into the three streams: its opcode, the fields its form uses (refusing a
/// set one it does not), its AUX words.
pub(super) fn instruction(c: &mut Code, t: &mut Tables, op: Op, w: &[u32], func: usize, nregs: u8) -> Result<(), String> {
    c.ops.u8(op as u8);
    let i = w[0];
    let unused = || Err(format!("{op:?}: a field its form does not use is not 0"));
    match opcode::form(op).layout {
        Layout::Abc(a, b, x) => {
            // A return's B is the frame's register count (the verifier saw it): not written.
            let b = match op {
                Op::Ret | Op::RetUndef if opcode::b(i) != nregs as usize => return Err(format!("{op:?}: B is not the register count")),
                Op::Ret | Op::RetUndef => Field::No,
                _ => b,
            };
            let vb = if b == Field::No { 0 } else { opcode::b(i) };
            for (f, v) in [(a, opcode::a(i)), (b, vb), (x, opcode::c(i))] {
                match f {
                    Field::No if v != 0 => return unused(),
                    Field::No => {}
                    _ => c.bytes.u8(v as u8),
                }
            }
        }
        Layout::Abx(a, bx) => {
            match a {
                Field::No if opcode::a(i) != 0 => return unused(),
                Field::No => {}
                _ => c.bytes.u8(opcode::a(i) as u8),
            }
            match bx {
                Field::No if opcode::bx(i) != 0 => return unused(),
                Field::No => {}
                Field::Imm => c.nums.z(opcode::sbx(i) as i64),
                // A function's closures are of the functions before it, mostly the ones right
                // before (nested functions are finished first).
                Field::Func => c.nums.z(func as i64 - 1 - opcode::bx(i) as i64),
                _ => c.nums.len(opcode::bx(i)),
            }
        }
        Layout::J => c.nums.z(opcode::sj(i) as i64),
    }
    let o = &mut c.nums;
    let empty = |words: &[u32]| if words.iter().all(|x| *x == 0) { Ok(()) } else { Err(format!("{op:?}: a cache that is not empty")) };
    match opcode::form(op).aux {
        Aux::None => {}
        Aux::Jump => o.z(w[1] as i32 as i64),
        Aux::Atom => o.n(t.atom(w[1]) as u64),
        Aux::Key if w[1] & SUPER_KEY_REG != 0 => {
            if w[1] & !(SUPER_KEY_REG | 0xff) != 0 {
                return Err(format!("{op:?}: a key word that is neither a name nor a register"));
            }
            o.n(((w[1] & 0xff) as u64) << 1 | 1);
        }
        Aux::Key => o.n((t.atom(w[1]) as u64) << 1),
        Aux::Mode | Aux::ClassInfo => o.n(w[1] as u64),
        Aux::Shape => o.n(t.shape((w[1] as u64 | (w[2] as u64) << 32) as usize) as u64),
        Aux::PropCache => {
            empty(&w[2..7])?;
            o.n(t.atom(w[1]) as u64);
        }
        Aux::PrivCache => empty(&w[1..5])?,
        Aux::PrivCheck => {
            empty(&w[1..4])?;
            o.n(t.atom(w[4]) as u64);
        }
        Aux::Field => {
            empty(&w[2..4])?;
            o.n(t.atom(w[1]) as u64);
            o.z(w[4] as i32 as i64);
        }
        Aux::FieldNum => {
            empty(&w[2..4])?;
            o.n(t.atom(w[1]) as u64);
        }
        Aux::ElemField => {
            empty(&w[2..4])?;
            o.n(t.atom(w[1]) as u64);
            o.n(w[4] as u64);
        }
        // The constructor as a function index is (from this one, as `Closure`'s), the fields'
        // arguments (one number of their two words), the dense fields, the miss.
        Aux::Struct => {
            o.z(func as i64 - 1 - w[1] as i64);
            o.n(w[2] as u64 | (w[3] as u64) << 32);
            o.n(w[4] as u64);
            o.z(w[5] as i32 as i64);
        }
        // An inlined body's guards: the function as `NewStruct`'s constructor is, the miss; a
        // getter's name first, its cache left out.
        Aux::FnGuard => {
            o.z(func as i64 - 1 - w[1] as i64);
            o.z(w[2] as i32 as i64);
        }
        Aux::GetterGuard => {
            empty(&w[2..7])?;
            o.n(t.atom(w[1]) as u64);
            o.z(func as i64 - 1 - w[7] as i64);
            o.z(w[8] as i32 as i64);
        }
    }
    Ok(())
}

/// The functions' records and their code's three streams, which fill the tables, and the array
/// templates in their order.
pub(super) fn functions<'m>(module: &'m Module, t: &mut Tables) -> Result<(Out, Code, Vec<&'m [Value]>), String> {
    let mut arrays: Vec<&[Value]> = Vec::new();
    let mut code = Code::default();
    let mut f = Out::default();
    f.len(module.protos().len());
    for (func, p) in module.protos().iter().enumerate() {
        f.n(t.name(&p.name) as u64);
        for b in [p.nparams, p.nregs, p.length, p.rest as u8, p.flags, p.inst_slots] {
            f.u8(b);
        }
        f.u8(p.sig.is_some() as u8 | (!p.layout_fields.is_empty() as u8) << 1 | (!p.layout_values.is_empty() as u8) << 2 | (!p.hints.is_empty() as u8) << 3);
        if let Some(sig) = &p.sig {
            f.u8(ty_byte(sig.ret));
            f.len(sig.params.len());
            for ty in &sig.params {
                f.u8(ty_byte(*ty));
            }
        }
        if !p.layout_fields.is_empty() {
            f.len(p.layout_fields.len());
            for (key, ty) in &p.layout_fields {
                f.n(t.atom(*key) as u64);
                f.u8(ty_byte(*ty));
            }
        }
        // The values of the layout's fields (the verifier saw one for each, numbers and
        // primitives only): as an array template's, with no count (the layout's).
        if !p.layout_values.is_empty() {
            for v in &p.layout_values {
                element(&mut f, *v);
            }
        }
        // The declared kinds: each instruction's index as its difference from the one before.
        if !p.hints.is_empty() {
            f.len(p.hints.len());
            let mut last = 0;
            for (pc, code) in &p.hints {
                f.n((*pc - last) as u64);
                f.u8(*code);
                last = *pc;
            }
        }
        f.len(p.upvals.len());
        for (local, ix) in &p.upvals {
            f.u8(*local as u8);
            f.u8(*ix);
        }
        f.len(p.handlers.len());
        for h in &p.handlers {
            // The verifier saw that a handler covers at least one instruction.
            f.n(h.start as u64);
            f.n((h.end - h.start) as u64);
            f.n(h.target as u64);
            f.u8(h.reg);
        }
        f.len(p.k.len());
        let mut before = -1;
        for v in &p.k {
            let k = if v.is_bigint() {
                Konst::Big(t.text(unsafe { crate::bigint::text(*v, 10) }.iter().map(|&c| c as u16).collect()))
            } else if v.is_heap() {
                // The verifier saw that a heap constant is a string or a BigInt.
                let u = unsafe { crate::string::units(v.ptr::<crate::string::Str>()) };
                Konst::Str(t.text((0..u.len()).map(|i| u.at(i)).collect()))
            } else {
                Konst::Num(v.bits())
            };
            let ix = t.konst(k) as i64;
            f.z(ix - before - 1);
            before = ix;
        }
        // The templates are the file's next ones, each a function's own.
        f.len(p.arrays.len());
        arrays.extend(p.arrays.iter().map(|a| &**a));
        // Its instructions are the streams' next.
        f.len(p.code.len());
        let mut pc = 0;
        while pc < p.code.len() {
            let op = opcode::op_of(p.code[pc]);
            let w = &p.code[pc..pc + opcode::len(op)];
            instruction(&mut code, t, op, w, func, p.nregs)?;
            pc += w.len();
        }
    }
    Ok((f, code, arrays))
}

/// The texts of the slots' names.
pub(super) fn names(module: &Module, t: &mut Tables) -> Vec<u32> {
    module.slots().iter().map(|s| t.name(s)).collect()
}

/// A table of texts as the file has it: the count, then each text's length and units.
pub(super) fn texts(w: &mut Out, texts: &[Vec<u16>]) {
    w.len(texts.len());
    for text in texts {
        let wide = text.iter().any(|u| *u > 0xff);
        w.n((text.len() as u64) << 1 | wide as u64);
        if wide {
            for u in text {
                w.b.extend_from_slice(&u.to_le_bytes());
            }
        } else {
            w.b.extend(text.iter().map(|u| *u as u8));
        }
    }
}

/// The module's sources, when its functions have debug information: one list for all of them.
pub(super) fn sources_of(module: &Module) -> Result<Option<Arc<[Source]>>, String> {
    let protos = module.protos();
    let first = protos.first().and_then(|p| p.sources.clone());
    let same = |s: &Option<Arc<[Source]>>| match (s, &first) {
        (None, None) => true,
        (Some(s), Some(f)) => Arc::ptr_eq(s, f) || **s == **f,
        _ => false,
    };
    if !protos.iter().all(|p| same(&p.sources)) {
        return Err("functions of one module with different debug information".into());
    }
    Ok(first)
}

/// The source most of a function's positions name (the first of those named most): its
/// positions in another are the exceptions.
pub(super) fn main_source(positions: &[Pos]) -> u32 {
    let mut counts: Vec<(u32, u32)> = Vec::new();
    for p in positions {
        match counts.iter_mut().find(|(s, _)| *s == p.source) {
            Some((_, n)) => *n += 1,
            None => counts.push((p.source, 1)),
        }
    }
    let mut best = counts[0];
    for c in &counts[1..] {
        if c.1 > best.1 {
            best = *c;
        }
    }
    best.0
}

/// The prefix `p` of a real name that is `p.<name>` (`get p.<x>` for a getter named `get <x>`):
/// a class member's, which the file gives as the prefix alone.
pub(super) fn member_prefix<'r>(name: &str, real: &'r str) -> Option<&'r str> {
    let (name, real) = match (name.split_once(' '), real.split_once(' ')) {
        (Some((a, n)), Some((b, r))) if a == b && (a == "get" || a == "set") => (n, r),
        (None, None) => (name, real),
        _ => return None,
    };
    let prefix = real.strip_suffix(name)?.strip_suffix('.')?;
    (!prefix.is_empty()).then_some(prefix)
}

/// A member's real name from its prefix and the function's own name (`member_prefix` undone).
pub(super) fn member_name(prefix: &str, name: &str) -> String {
    match name.split_once(' ') {
        Some((a @ ("get" | "set"), n)) => format!("{a} {prefix}.{n}"),
        _ => format!("{prefix}.{name}"),
    }
}

/// The debug section (see the module comment): the sources, each function's real name and
/// positions, with the texts they name in a table of the section's own.
pub(super) fn debug_section(module: &Module, sources: &[Source]) -> Result<Out, String> {
    let mut table: Vec<Vec<u16>> = Vec::new();
    let mut ix: HashMap<Vec<u16>, u64> = HashMap::new();
    let mut text = |s: &str| -> u64 {
        let units: Vec<u16> = s.encode_utf16().collect();
        *ix.entry(units.clone()).or_insert_with(|| {
            table.push(units);
            table.len() as u64 - 1
        })
    };
    let source_names: Vec<u64> = sources.iter().map(|s| text(&s.name)).collect();
    let real: Vec<u64> = module
        .protos()
        .iter()
        .map(|p| match p.real_name.as_deref() {
            None => 0,
            Some(n) => match member_prefix(&p.name, n).filter(|prefix| member_name(prefix, &p.name) == n) {
                Some(prefix) => text(prefix) << 1 | 1,
                None => (text(n) + 1) << 1,
            },
        })
        .collect();
    let mut d = Out::default();
    texts(&mut d, &table);
    d.len(sources.len());
    for (s, name) in sources.iter().zip(source_names) {
        d.n(name);
        d.u8(s.script as u8);
    }
    // The functions' records, then their positions as a stream of their own.
    let mut ps = Out::default();
    let (mut line, mut col) = (1u32, 1u32);
    let mut before = 0u32;
    for (p, real) in module.protos().iter().zip(real) {
        d.n(real);
        d.len(p.positions.len());
        if p.positions.is_empty() {
            continue;
        }
        let own = main_source(&p.positions);
        d.n(if own == before { 0 } else { own as u64 + 1 });
        before = own;
        let mut pc = 0u32;
        for pos in &p.positions {
            if pos.pc < pc || pos.source as usize >= sources.len() {
                return Err("positions out of order or of no source".into());
            }
            ps.n((pos.pc - pc) as u64);
            pc = pos.pc;
            if pos.source != own {
                ps.n(1);
                ps.n(pos.source as u64);
                ps.n(pos.line as u64);
                ps.n(pos.col as u64);
                continue;
            }
            let dline = pos.line as i64 - line as i64;
            ps.n(zig(dline) << 1);
            if dline == 0 {
                ps.z(pos.col as i64 - col as i64);
            } else {
                ps.n(pos.col as u64);
            }
            (line, col) = (pos.line, pos.col);
        }
    }
    d.b.extend_from_slice(&ps.b);
    Ok(d)
}

/// The module as a bytecode file, with no preamble (`with_preamble` gives it one). `globals` is
/// how many of its first slots are the realm's globals (the length of the list it was compiled
/// with). `debug`: with the debug section, when the module has debug information (the positions,
/// the sources, the real names); without it a stack names a function by its place in the module.
/// Only a module as the compiler made it can be written, one that has not run: an inline cache
/// the interpreter filled is this process's, and the verifier refuses it.
pub fn write(module: &Module, globals: usize, debug: bool) -> Result<Vec<u8>, String> {
    crate::verify::verify(module).map_err(|e| format!("bytecode verification failed: {e}"))?;
    if globals > module.slots().len() {
        return Err("more globals than the module has slots".into());
    }
    let sources = sources_of(module)?;
    let _rt = rt::lock();
    // Written twice: the first time counts how many times each text, constant and shape is
    // named, the second gives the most named the smallest indices (`Tables::by_use`).
    let mut counted = Tables::default();
    functions(module, &mut counted)?;
    names(module, &mut counted);
    let mut t = counted.by_use();
    let (f, code, arrays) = functions(module, &mut t)?;
    let slot_names = names(module, &mut t);

    let mut w = Out { b: Vec::with_capacity(f.b.len() + 1024) };
    w.b.extend_from_slice(&MAGIC);
    w.b.extend_from_slice(&VERSION.to_le_bytes());
    w.b.extend_from_slice(&opcodes().to_le_bytes());
    w.b.extend_from_slice(&0u32.to_le_bytes());
    let host = host_section(module.imports());
    let Ok(host_len) = u32::try_from(host.b.len()) else { return Err("an import table of more than 4 GB".into()) };
    w.b.extend_from_slice(&host_len.to_le_bytes());
    w.b.extend_from_slice(&host.b);
    // The module's length, known at the end.
    let module_at = w.b.len();
    w.b.extend_from_slice(&0u32.to_le_bytes());
    texts(&mut w, &t.texts);
    w.len(t.shapes.len());
    for (cap, keys, kinds) in &t.shapes {
        w.n((*cap as u64) << 1 | kinds.is_some() as u64);
        w.len(keys.len());
        for k in keys {
            w.n(*k as u64);
        }
        for k in kinds.iter().flatten() {
            w.u8(ty_byte(*k));
        }
    }
    w.len(globals);
    w.len(module.slots().len());
    for (name, ty) in slot_names.iter().zip(module.slot_types()) {
        w.n(*name as u64);
        match ty {
            SlotTy::Dyn => w.u8(0),
            SlotTy::F64 => w.u8(1),
            SlotTy::I32 => w.u8(2),
            SlotTy::Fn(i) => {
                w.u8(3);
                w.n(*i as u64);
            }
            SlotTy::Host(i) => {
                w.u8(4);
                w.n(*i as u64);
            }
        }
    }
    w.len(t.consts.len());
    for k in &t.consts {
        match *k {
            Konst::Str(text) => w.n((text as u64) << 2 | 1),
            Konst::Big(text) => w.n((4 + text as u64) << 2 | 3),
            Konst::Num(bits) => {
                // SAFETY: the bits of a constant that is no heap value.
                let v = unsafe { Value::from_bits(bits) };
                if v.is_int() {
                    w.n(zig(v.as_int() as i64) << 2);
                } else if let Some(p) = prim_index(v) {
                    w.n(p << 2 | 3);
                } else {
                    w.n(2);
                    w.f64(bits);
                }
            }
        }
    }
    w.len(arrays.len());
    for a in &arrays {
        template(&mut w, a);
    }
    w.len(module.main());
    let parts = [&f, &code.ops, &code.bytes, &code.nums];
    for s in parts {
        w.len(s.b.len());
    }
    for s in parts {
        w.b.extend_from_slice(&s.b);
    }
    let len = w.b.len() - module_at - 4;
    let Ok(len) = u32::try_from(len) else { return Err("a module of more than 4 GB".into()) };
    w.b[module_at..module_at + 4].copy_from_slice(&len.to_le_bytes());
    if let (true, Some(sources)) = (debug, &sources) {
        let d = debug_section(module, sources)?;
        w.b.extend_from_slice(&d.b);
    }
    Ok(w.b)
}

/// The size of a file's debug section and where it starts, which is where a tool cuts it off;
/// None for bytes that are not a file of this version.
pub fn debug_size(bytes: &[u8]) -> Option<(usize, usize)> {
    if !fits(bytes) {
        return None;
    }
    let pre = preamble(bytes)?.len();
    let host = PREAMBLE_AT + 4 + pre;
    let at = host + 4 + u32::from_le_bytes(bytes.get(host..host + 4)?.try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().unwrap()) as usize;
    let start = at + 4 + len;
    (start <= bytes.len()).then(|| (bytes.len() - start, start))
}
