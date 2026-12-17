//! Reading a file into a module: every field checked against the file's own bounds before it is
//! used, the names and constants made, the code's references put back.

use super::*;

// ---------------------------------------------------------------------------------------------
// Reading.

pub(super) type R<T> = Result<T, LoadError>;

pub(super) fn bad<T>(what: &str) -> R<T> {
    Err(LoadError::Malformed(what.to_string()))
}

pub(super) struct Reader<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) at: usize,
}

impl<'a> Reader<'a> {
    pub(super) fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    pub(super) fn take(&mut self, n: usize) -> R<&'a [u8]> {
        if self.left() < n {
            return bad("the file ends early");
        }
        let s = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }

    pub(super) fn u8(&mut self) -> R<u8> {
        match self.bytes.get(self.at) {
            Some(b) => {
                self.at += 1;
                Ok(*b)
            }
            None => bad("the file ends early"),
        }
    }

    pub(super) fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub(super) fn f64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    /// A varint of up to 64 bits, in no more bytes than it needs.
    pub(super) fn n(&mut self) -> R<u64> {
        let first = self.u8()?;
        if first < 0x80 {
            return Ok(first as u64);
        }
        let mut v = (first & 0x7f) as u64;
        let mut shift = 7;
        loop {
            let b = self.u8()?;
            if shift == 63 && b > 1 {
                return bad("a number past 64 bits");
            }
            v |= ((b & 0x7f) as u64) << shift;
            if b < 0x80 {
                if b == 0 {
                    return bad("a number in more bytes than it needs");
                }
                return Ok(v);
            }
            shift += 7;
        }
    }

    /// A varint that is at most `max`.
    pub(super) fn upto(&mut self, max: u64) -> R<u64> {
        let v = self.n()?;
        if v > max {
            return bad("a number past its field");
        }
        Ok(v)
    }

    pub(super) fn n32(&mut self) -> R<u32> {
        Ok(self.upto(u32::MAX as u64)? as u32)
    }

    /// A zigzag varint in `min..=max`.
    pub(super) fn z(&mut self, min: i64, max: i64) -> R<i64> {
        let v = unzig(self.n()?);
        if v < min || v > max {
            return bad("a number past its field");
        }
        Ok(v)
    }

    /// A count of items of at least `size` bytes each: no more than the file has left, so a
    /// forged count reserves no memory the file does not pay for.
    pub(super) fn count(&mut self, size: usize) -> R<usize> {
        let n = self.n()?;
        if n > (self.left() / size) as u64 {
            return bad("a count larger than the file");
        }
        Ok(n as usize)
    }

    /// An index into a table of `len` items.
    pub(super) fn index(&mut self, len: usize, what: &str) -> R<usize> {
        let i = self.n()?;
        if i >= len as u64 {
            return bad(what);
        }
        Ok(i as usize)
    }

    pub(super) fn ty(&mut self) -> R<Ty> {
        match self.u8()? {
            0 => Ok(Ty::Dyn),
            1 => Ok(Ty::F64),
            2 => Ok(Ty::I32),
            _ => bad("an unknown type"),
        }
    }

    /// A name of the host section: UTF-8, at most `imports::NAME_MAX` bytes.
    pub(super) fn name(&mut self) -> R<String> {
        let n = self.upto(crate::imports::NAME_MAX as u64)? as usize;
        match core::str::from_utf8(self.take(n)?) {
            Ok(s) => Ok(s.to_string()),
            Err(_) => bad("a name that is not UTF-8"),
        }
    }

    /// A declared type (`Out::declared`).
    pub(super) fn declared(&mut self) -> R<crate::host::TypeDesc> {
        let Some(&kind) = crate::imports::DECLARED.get(self.u8()? as usize) else { return bad("an unknown declared type") };
        let elem = if kind == crate::host::TypeKind::View { self.u8()? } else { 0 };
        Ok(crate::host::TypeDesc { kind, elem, flags: self.u8()? })
    }
}

/// The host section: the bridges and the imports, checked as the verifier checks a table
/// (`Imports::check`).
pub(super) fn read_host(r: &mut Reader) -> R<crate::imports::Imports> {
    use crate::imports::{Bridge, Import, ImportSig, Imports};
    let mut t = Imports::default();
    let n = r.count(2)?;
    for _ in 0..n {
        let name = r.name()?;
        let level = r.n32()?;
        t.bridges.push(Bridge { name, level });
    }
    let n = r.count(3)?;
    for _ in 0..n {
        let bridge = r.n32()?;
        let name = r.name()?;
        let flags = r.u8()?;
        if flags & !3 != 0 {
            return bad("an import's unknown flag");
        }
        let sig = if flags & 2 != 0 {
            let n = r.count(2)?;
            let mut params = Vec::with_capacity(n);
            for _ in 0..n {
                params.push(r.declared()?);
            }
            Some(ImportSig { params, result: r.declared()? })
        } else {
            None
        };
        t.functions.push(Import { bridge, name, sig, optional: flags & 1 != 0 });
    }
    if r.left() != 0 {
        return bad("bytes after the imports");
    }
    t.check().map_err(|e| LoadError::Malformed(format!("the import table: {e}")))?;
    Ok(t)
}

/// What a bytecode file of this version imports from its host (`imports.rs`): the bridges it
/// needs with their levels, the functions with their declared signatures. Read from the file's
/// host section alone, which comes right after the preamble: no module is read, nothing is
/// verified, no engine is needed.
pub fn imports(bytes: &[u8]) -> R<crate::imports::Imports> {
    if !is_bytecode(bytes) {
        return Err(LoadError::NotBytecode);
    }
    if !fits(bytes) {
        return Err(LoadError::Version);
    }
    let mut r = Reader { bytes, at: PREAMBLE_AT };
    let n = r.u32()? as usize;
    r.take(n)?;
    let n = r.u32()? as usize;
    read_host(&mut Reader { bytes: r.take(n)?, at: 0 })
}

/// The file's texts while it is read: the bytes of each (one or two per unit), its atom once a
/// name asked for it, and its string cell once a constant did (or its BigInt's).
pub(super) struct Names<'a> {
    pub(super) texts: Vec<(bool, &'a [u8])>,
    pub(super) atoms: Vec<Option<u32>>,
    /// The cells made so far, one count each that this table holds (released when it is
    /// dropped: a function that takes one takes a count of its own).
    pub(super) strings: Vec<Option<Value>>,
    pub(super) bigints: Vec<Option<Value>>,
}

impl Names<'_> {
    pub(super) fn get(&self, ix: usize) -> R<(bool, &[u8])> {
        match self.texts.get(ix) {
            Some(t) => Ok(*t),
            None => bad("a text index past the texts"),
        }
    }

    pub(super) fn units(&self, ix: usize) -> R<Vec<u16>> {
        let (wide, bytes) = self.get(ix)?;
        Ok(if wide { bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect() } else { bytes.iter().map(|b| *b as u16).collect() })
    }

    pub(super) fn atom(&mut self, ix: usize) -> R<u32> {
        if let Some(Some(a)) = self.atoms.get(ix) {
            return Ok(*a);
        }
        let a = build::intern_units(&self.units(ix)?);
        self.atoms[ix] = Some(a);
        Ok(a)
    }

    /// The text as a name of the module (a function's, a slot's, the source's): UTF-8, so no
    /// lone surrogate.
    pub(super) fn name(&self, ix: usize) -> R<String> {
        match String::from_utf16(&self.units(ix)?) {
            Ok(s) => Ok(s),
            Err(_) => bad("a name with a lone surrogate"),
        }
    }

    /// The BigInt constant whose decimal text this is, with a count for the caller.
    pub(super) fn bigint(&mut self, ix: usize) -> R<Value> {
        let v = match self.bigints.get(ix) {
            Some(Some(v)) => *v,
            _ => {
                let u = self.units(ix)?;
                let digits = u.strip_prefix(&[b'-' as u16]).unwrap_or(&u);
                // Only digits (and a sign): what `bigint::parse` takes besides is no text the
                // writer writes.
                if digits.is_empty() || digits.iter().any(|c| !(b'0' as u16..=b'9' as u16).contains(c)) {
                    return bad("a BigInt constant that is no decimal integer");
                }
                let Some(v) = crate::bigint::parse(crate::string::Units::Wide(&u)) else { return bad("a BigInt constant past the size limit") };
                self.bigints[ix] = Some(v);
                v
            }
        };
        unsafe { crate::object::incref(v) };
        Ok(v)
    }

    /// The string constant with this text, with a count for the caller.
    pub(super) fn string(&mut self, ix: usize) -> R<Value> {
        let v = match self.strings.get(ix) {
            Some(Some(v)) => *v,
            _ => {
                let v = build::string(&self.units(ix)?);
                self.strings[ix] = Some(v);
                v
            }
        };
        unsafe { crate::object::incref_if_heap(v) };
        Ok(v)
    }
}

impl Drop for Names<'_> {
    fn drop(&mut self) {
        let _rt = rt::lock();
        for v in self.strings.drain(..).chain(self.bigints.drain(..)).flatten() {
            unsafe { crate::object::decref_if_heap(v) };
        }
    }
}

/// String constants made for a function that is not built yet: released if the read fails.
pub(super) struct Constants(Vec<Value>);

impl Drop for Constants {
    fn drop(&mut self) {
        let _rt = rt::lock();
        for v in self.0.drain(..) {
            if v.is_heap() {
                unsafe { crate::object::decref(v) };
            }
        }
    }
}

/// A constant of the file: a number or a primitive, a string's text, or a BigInt's.
#[derive(Clone, Copy)]
pub(super) enum Pooled {
    Value(Value),
    Text(usize),
    Big(usize),
}

/// A template's value in form 0.
pub(super) fn read_element(r: &mut Reader) -> R<Value> {
    let head = r.n()?;
    let payload = head >> 2;
    Ok(match head & 3 {
        0 => match i32::try_from(unzig(payload)) {
            Ok(i) => Value::int(i),
            Err(_) => return bad("an int32 past its bits"),
        },
        1 => {
            let m = unzig(payload);
            let e = r.u8()? as usize;
            if m.abs() > MANTISSA || e >= POW10.len() {
                return bad("a decimal past what a double holds exactly");
            }
            Value::number(m as f64 / POW10[e])
        }
        2 => {
            if payload != 0 {
                return bad("a double with a payload");
            }
            // SAFETY: a double's bits are no pointer (the test below).
            let v = unsafe { Value::from_bits(r.f64()?) };
            if !v.is_double() {
                return bad("a double that is not one");
            }
            v
        }
        _ => {
            if payload > 3 {
                return bad("an unknown primitive");
            }
            Value::prim(payload as u32)
        }
    })
}

/// A template.
pub(super) fn read_template(r: &mut Reader) -> R<Box<[Value]>> {
    let n = r.count(1)?;
    let mut values = Vec::with_capacity(n);
    match r.u8()? {
        0 => {
            for _ in 0..n {
                values.push(read_element(r)?);
            }
        }
        form @ (1 | 2) => {
            let e = r.u8()? as usize;
            if e >= POW10.len() {
                return bad("a decimal past what a double holds exactly");
            }
            let mut m = 0i64;
            for _ in 0..n {
                let d = r.z(-2 * MANTISSA, 2 * MANTISSA)?;
                m = if form == 2 { m + d } else { d };
                if m.abs() > MANTISSA {
                    return bad("a decimal past what a double holds exactly");
                }
                values.push(Value::literal(m as f64 / POW10[e]));
            }
        }
        _ => return bad("an unknown form of array"),
    }
    Ok(values.into_boxed_slice())
}

/// A module slot of the file as the realm's, when the slots are not the file's (`moved`), within
/// its field.
pub(super) fn slot(s: u32, moved: Option<&dyn Fn(u32) -> Option<u32>>, max: u32) -> R<u32> {
    match moved {
        None => Ok(s),
        Some(to) => match to(s).filter(|s| *s <= max) {
            Some(s) => Ok(s),
            None => bad("a module slot past its field"),
        },
    }
}

/// A function of the module named in an AUX word (`NewStruct`'s constructor, an inlined body's
/// guard's function): from the function being read, as a closure's is. Whether it is one of the
/// module's is the verifier's.
pub(super) fn function_word(nums: &mut Reader, read: usize) -> R<u32> {
    let f = read as i64 - 1 - nums.z(i32::MIN as i64, i32::MAX as i64)?;
    if !(0..=u32::MAX as i64).contains(&f) {
        return bad("a function index past its word");
    }
    Ok(f as u32)
}

/// One field of A, B or C (a byte), or 0 when the form does not use it.
pub(super) fn byte_field(r: &mut Reader, f: Field, moved: Option<&dyn Fn(u32) -> Option<u32>>) -> R<u32> {
    match f {
        Field::No => Ok(0),
        Field::Slot => slot(r.u8()? as u32, moved, 0xff),
        _ => Ok(r.u8()? as u32),
    }
}

/// The most words an instruction occupies (an inlined getter's guard: `GuardGetter`): each takes
/// one byte of the opcodes' stream, which bounds the words a function's count may ask for.
pub(super) const MOST_WORDS: usize = 9;

const _: () = {
    let mut op = 0;
    while op < crate::interp::OP_LEN.len() {
        assert!(crate::interp::OP_LEN[op] as usize <= MOST_WORDS);
        op += 1;
    }
};

/// The module of a bytecode file, verified. `globals` are the realm's global names
/// (`Realm::global_names`): the module's first slots, whatever list the file was compiled with,
/// as long as the realm has every global the file names.
pub fn read(bytes: &[u8], globals: &[&str]) -> R<Module> {
    read_module(bytes, globals, true)
}

/// `read` of a file that `read` has accepted before, not verified again: the same bytes give the
/// same module. What a host that keeps a verified program and runs it many times reads it with.
///
/// # Safety
///
/// `read(bytes, globals)` returned `Ok` in this process, for these bytes and these globals.
pub unsafe fn read_verified(bytes: &[u8], globals: &[&str]) -> R<Module> {
    read_module(bytes, globals, false)
}

pub(super) fn read_module(bytes: &[u8], globals: &[&str], verify: bool) -> R<Module> {
    if !is_bytecode(bytes) {
        return Err(LoadError::NotBytecode);
    }
    let mut r = Reader { bytes, at: MAGIC.len() };
    if r.u32()? != VERSION || r.u32()? != opcodes() {
        return Err(LoadError::Version);
    }
    let n = r.u32()? as usize;
    let lines_before = r.take(n)?.iter().filter(|b| **b == b'\n').count() as u32;
    let n = r.u32()? as usize;
    let imports = read_host(&mut Reader { bytes: r.take(n)?, at: 0 })?;
    // The module, then the debug section to the end of the file (none when the file ends there).
    let n = r.u32()? as usize;
    let module = r.take(n)?;
    let debug = &bytes[r.at..];
    let mut r = Reader { bytes: module, at: 0 };
    let _rt = rt::lock();

    let n = r.count(1)?;
    let mut texts = Vec::with_capacity(n);
    for _ in 0..n {
        let head = r.n()?;
        let wide = head & 1 == 1;
        let len = head >> 1;
        if len > (r.left() >> wide as usize) as u64 {
            return bad("a text longer than the file");
        }
        texts.push((wide, r.take((len as usize) << wide as usize)?));
    }
    let mut names = Names { atoms: vec![None; texts.len()], strings: vec![None; texts.len()], bigints: vec![None; texts.len()], texts };

    let n = r.count(2)?;
    let mut shapes = Vec::with_capacity(n);
    for _ in 0..n {
        let head = r.n32()?;
        let (cap, typed) = (head >> 1, head & 1 == 1);
        let k = r.count(1)?;
        if cap == 0 || cap > LITERAL_SLOTS || k as u32 > cap {
            return bad("an object literal's shape larger than the compiler makes");
        }
        if typed && k > crate::structs::MAX_FIELDS {
            return bad("a typed object literal's shape larger than the compiler makes");
        }
        let mut keys: Vec<(u32, Ty)> = Vec::with_capacity(k);
        for _ in 0..k {
            let key = r.index(names.texts.len(), "a text index past the texts")?;
            let key = names.atom(key)?;
            if keys.iter().any(|(a, _)| *a == key) {
                return bad("an object literal's shape with a key twice");
            }
            keys.push((key, Ty::Dyn));
        }
        if typed {
            for f in &mut keys {
                f.1 = r.ty()?;
            }
            // One form for each shape: a literal of no number's slot is written untyped.
            if keys.iter().all(|f| f.1 == Ty::Dyn) {
                return bad("a typed object literal's shape with no number's slot");
            }
        }
        shapes.push(build::typed_literal_shape(&keys, cap));
    }

    // The slots: the realm's globals first, then the module's own. A global of the file is
    // found by its name.
    let file_globals = r.n()?;
    let n = r.count(2)?;
    if file_globals > n as u64 {
        return bad("more globals than slots");
    }
    let file_globals = file_globals as usize;
    let mut slots: Vec<String> = globals.iter().map(|g| g.to_string()).collect();
    let mut slot_types = vec![SlotTy::Dyn; slots.len()];
    let by_name: HashMap<&str, u32> = globals.iter().enumerate().map(|(i, g)| (*g, i as u32)).collect();
    let mut slot_map: Vec<u32> = Vec::with_capacity(n);
    let mut fn_slots = Vec::new();
    for i in 0..n {
        let name = r.index(names.texts.len(), "a text index past the texts")?;
        let name = names.name(name)?;
        let ty = match r.u8()? {
            0 => SlotTy::Dyn,
            1 => SlotTy::F64,
            2 => SlotTy::I32,
            3 => {
                let f = r.upto(u16::MAX as u64)? as u16;
                fn_slots.push(f);
                SlotTy::Fn(f)
            }
            4 => SlotTy::Host(r.upto(u16::MAX as u64)? as u16),
            _ => return bad("an unknown slot type"),
        };
        if i < file_globals {
            let Some(at) = by_name.get(name.as_str()) else { return Err(LoadError::Global(name)) };
            if ty != SlotTy::Dyn {
                return bad("a typed global");
            }
            slot_map.push(*at);
        } else {
            slot_map.push(slots.len() as u32);
            slots.push(name);
            slot_types.push(ty);
        }
    }
    let same_slots = slot_map.iter().enumerate().all(|(i, s)| *s == i as u32);
    let to_slot = |s: u32| slot_map.get(s as usize).copied();
    let moved: Option<&dyn Fn(u32) -> Option<u32>> = if same_slots { None } else { Some(&to_slot) };

    let n = r.count(1)?;
    let mut pool = Vec::with_capacity(n);
    for _ in 0..n {
        let head = r.n()?;
        let payload = head >> 2;
        pool.push(match head & 3 {
            0 => match i32::try_from(unzig(payload)) {
                Ok(i) => Pooled::Value(Value::int(i)),
                Err(_) => return bad("an int32 past its bits"),
            },
            1 => {
                if payload >= names.texts.len() as u64 {
                    return bad("a text index past the texts");
                }
                Pooled::Text(payload as usize)
            }
            2 => {
                if payload != 0 {
                    return bad("a double with a payload");
                }
                // SAFETY: the bits are no pointer anything follows (the test below); what else is
                // no number the verifier refuses. A heap pattern must not reach a `Proto`, which
                // would release it.
                let v = unsafe { Value::from_bits(r.f64()?) };
                if !v.is_double() {
                    return bad("a double that is not one");
                }
                Pooled::Value(v)
            }
            _ => {
                if payload > 3 {
                    if payload - 4 >= names.texts.len() as u64 {
                        return bad("a text index past the texts");
                    }
                    Pooled::Big((payload - 4) as usize)
                } else {
                    Pooled::Value(Value::prim(payload as u32))
                }
            }
        });
    }

    // The templates, each taken by the function that names it next (no two share one: a file
    // makes no more values than it holds).
    let n = r.count(2)?;
    let mut arrays = Vec::with_capacity(n);
    for _ in 0..n {
        arrays.push(read_template(&mut r)?);
    }
    let mut arrays = arrays.into_iter();

    let main = r.n()?;
    // The functions' records, then their instructions in their order as three streams: the
    // opcodes, the operands that are a byte, the varints. Each part is a reader of its own.
    let lengths = [r.n()?, r.n()?, r.n()?, r.n()?];
    if lengths.iter().try_fold(0u64, |s, n| s.checked_add(*n)) != Some(r.left() as u64) {
        return bad("parts that are not the rest of the file");
    }
    let [mut r, mut ops, mut operands, mut nums] = lengths.map(|n| Reader { bytes: r.take(n as usize).expect("a part the lengths say is there"), at: 0 });
    // A function's record is at least 13 bytes: its name, the six of its header, the signature's
    // flag and five counts.
    let n = r.count(13)?;
    let mut protos: Vec<Proto> = Vec::with_capacity(n);
    for _ in 0..n {
        let name = r.index(names.texts.len(), "a text index past the texts")?;
        let name = names.name(name)?;
        let head = r.take(6)?;
        let (nparams, nregs, length, rest, flags, inst_slots) = (head[0], head[1], head[2], head[3], head[4], head[5]);
        if rest > 1 {
            return bad("an unknown rest flag");
        }
        let parts = r.u8()?;
        if parts & !15 != 0 {
            return bad("an unknown signature flag");
        }
        let sig = if parts & 1 != 0 {
            let ret = r.ty()?;
            let n = r.count(1)?;
            let mut params = Vec::with_capacity(n);
            for _ in 0..n {
                params.push(r.ty()?);
            }
            Some(Sig { params, ret })
        } else {
            None
        };
        let mut layout_fields = Vec::new();
        if parts & 2 != 0 {
            let n = r.count(1)?;
            if n == 0 || n > crate::func::MAX_LAYOUT_FIELDS {
                return bad("a layout of no fields or of too many");
            }
            for _ in 0..n {
                let t = r.index(names.texts.len(), "a text index past the texts")?;
                layout_fields.push((names.atom(t)?, r.ty()?));
            }
        }
        // The values of the layout's fields, one for each (the verifier checks what they are).
        let mut layout_values = Vec::new();
        if parts & 4 != 0 {
            if layout_fields.is_empty() {
                return bad("layout values without a layout");
            }
            for _ in 0..layout_fields.len() {
                layout_values.push(read_element(&mut r)?);
            }
        }
        // The declared kinds, by instruction: ascending (a guess: checked for no more than that).
        let mut hints: Vec<(u32, u8)> = Vec::new();
        if parts & 8 != 0 {
            let n = r.count(2)?;
            let mut at = 0u64;
            for k in 0..n {
                let step = r.n()?;
                if (k > 0 && step == 0) || step > u32::MAX as u64 - at {
                    return bad("declared kinds out of order");
                }
                at += step;
                hints.push((at as u32, r.u8()?));
            }
        }
        let n = r.count(2)?;
        let mut upvals = Vec::with_capacity(n);
        for _ in 0..n {
            let local = match r.u8()? {
                0 => false,
                1 => true,
                _ => return bad("an unknown capture flag"),
            };
            upvals.push((local, r.u8()?));
        }
        let n = r.count(4)?;
        let mut handlers = Vec::with_capacity(n);
        for _ in 0..n {
            let start = r.n32()?;
            let Some(end) = start.checked_add(r.n32()?) else { return bad("a handler past 32 bits") };
            handlers.push(Handler { start, end, target: r.n32()?, reg: r.u8()? });
        }
        let n = r.count(1)?;
        let mut k = Constants(Vec::with_capacity(n));
        // Each index from the one before, plus one.
        let mut before = -1i64;
        for _ in 0..n {
            let ix = before + 1 + r.z(-(pool.len() as i64), pool.len() as i64)?;
            if !(0..pool.len() as i64).contains(&ix) {
                return bad("a constant index past the constants");
            }
            before = ix;
            match pool[ix as usize] {
                Pooled::Value(v) => k.0.push(v),
                Pooled::Text(t) => k.0.push(names.string(t)?),
                Pooled::Big(t) => k.0.push(names.bigint(t)?),
            }
        }
        let n = r.n()?;
        if n > arrays.len() as u64 {
            return bad("more arrays than the file has");
        }
        let templates: Vec<Box<[Value]>> = arrays.by_ref().take(n as usize).collect();
        // The words as the function has them; its instructions are the streams' next.
        let n = r.n()?;
        if n > (ops.left() * MOST_WORDS) as u64 {
            return bad("a count larger than the file");
        }
        let n = n as usize;
        let mut code: Vec<u32> = Vec::with_capacity(n);
        while code.len() < n {
            let pc = code.len();
            let Some(op) = opcode::decode(ops.u8()? as u32) else { return bad("a byte that is no opcode") };
            let form = opcode::form(op);
            if n - pc < opcode::len(op) {
                return bad("an instruction cut short");
            }
            let mut word = op as u32;
            match form.layout {
                Layout::Abc(a, b, c) => {
                    word |= byte_field(&mut operands, a, moved)? << 8;
                    // A return's B is the frame's register count, not in the file.
                    word |= match op {
                        Op::Ret | Op::RetUndef => nregs as u32,
                        _ => byte_field(&mut operands, b, moved)?,
                    } << 16;
                    word |= byte_field(&mut operands, c, moved)? << 24;
                }
                Layout::Abx(a, bx) => {
                    word |= byte_field(&mut operands, a, moved)? << 8;
                    let v = match bx {
                        Field::No => 0,
                        Field::Imm => nums.z(i16::MIN as i64, i16::MAX as i64)? as i16 as u16 as u32,
                        Field::Slot => slot(nums.upto(0xffff)? as u32, moved, 0xffff)?,
                        // From the function before this one, backwards.
                        Field::Func => {
                            let f = protos.len() as i64 - 1 - nums.z(-0x10000, 0x10000)?;
                            if !(0..=0xffff).contains(&f) {
                                return bad("a function index past its field");
                            }
                            f as u32
                        }
                        _ => nums.upto(0xffff)? as u32,
                    };
                    word |= v << 16;
                }
                Layout::J => word |= (nums.z(-(1 << 23), (1 << 23) - 1)? as u32) << 8,
            }
            code.push(word);
            let at = code.len();
            code.resize(pc + opcode::len(op), 0);
            let words = &mut code[at..];
            match form.aux {
                Aux::None | Aux::PrivCache => {}
                Aux::Jump => words[0] = nums.z(i32::MIN as i64, i32::MAX as i64)? as i32 as u32,
                Aux::Atom | Aux::PropCache => {
                    let t = nums.index(names.texts.len(), "a text index past the texts")?;
                    words[0] = names.atom(t)?;
                }
                Aux::Key => {
                    let v = nums.n32()?;
                    words[0] = if v & 1 == 1 {
                        if v >> 1 > 0xff {
                            return bad("a key register past its field");
                        }
                        SUPER_KEY_REG | v >> 1
                    } else {
                        if v >> 1 >= names.texts.len() as u32 {
                            return bad("a text index past the texts");
                        }
                        names.atom((v >> 1) as usize)?
                    };
                }
                Aux::Mode | Aux::ClassInfo => words[0] = nums.n32()?,
                Aux::Shape => {
                    let s = shapes[nums.index(shapes.len(), "a shape index past the shapes")?] as u64;
                    (words[0], words[1]) = (s as u32, (s >> 32) as u32);
                }
                Aux::PrivCheck => {
                    let t = nums.index(names.texts.len(), "a text index past the texts")?;
                    words[3] = names.atom(t)?;
                }
                Aux::Field => {
                    let t = nums.index(names.texts.len(), "a text index past the texts")?;
                    words[0] = names.atom(t)?;
                    words[3] = nums.z(i32::MIN as i64, i32::MAX as i64)? as i32 as u32;
                }
                Aux::FieldNum => {
                    let t = nums.index(names.texts.len(), "a text index past the texts")?;
                    words[0] = names.atom(t)?;
                }
                Aux::ElemField => {
                    let t = nums.index(names.texts.len(), "a text index past the texts")?;
                    words[0] = names.atom(t)?;
                    words[3] = nums.n32()?;
                }
                Aux::FnGuard => {
                    words[0] = function_word(&mut nums, protos.len())?;
                    words[1] = nums.z(i32::MIN as i64, i32::MAX as i64)? as i32 as u32;
                }
                Aux::GetterGuard => {
                    let t = nums.index(names.texts.len(), "a text index past the texts")?;
                    words[0] = names.atom(t)?;
                    words[6] = function_word(&mut nums, protos.len())?;
                    words[7] = nums.z(i32::MIN as i64, i32::MAX as i64)? as i32 as u32;
                }
                Aux::Struct => {
                    words[0] = function_word(&mut nums, protos.len())?;
                    let map = nums.n()?;
                    (words[1], words[2]) = (map as u32, (map >> 32) as u32);
                    words[3] = nums.n32()?;
                    words[4] = nums.z(i32::MIN as i64, i32::MAX as i64)? as i32 as u32;
                }
            }
        }
        let k = core::mem::take(&mut k.0);
        // SAFETY: the heap constants are strings made above, one count each, which the proto
        // takes over; the rest of `Proto::new`'s contract is the verifier's, below.
        let mut p = unsafe { Proto::new(name, code, k, nparams, nregs, upvals, handlers) };
        p.length = length;
        p.rest = rest == 1;
        p.flags = flags;
        p.inst_slots = inst_slots;
        p.sig = sig;
        p.layout_fields = layout_fields.into_boxed_slice();
        p.hints = hints.into_boxed_slice();
        p.layout_values = layout_values.into_boxed_slice();
        p.arrays = templates;
        protos.push(p);
    }
    if r.left() != 0 {
        return bad("bytes after the functions");
    }
    if arrays.next().is_some() {
        return bad("an array no function takes");
    }
    if ops.left() + operands.left() + nums.left() != 0 {
        return bad("code no function has");
    }
    if main >= protos.len() as u64 {
        return bad("main is no function of the module");
    }
    if fn_slots.iter().any(|f| *f as usize >= protos.len()) {
        return bad("a slot of a function the module does not have");
    }
    drop(names);
    if !debug.is_empty() {
        read_debug(debug, &mut protos, lines_before)?;
    }
    // SAFETY: the protos were read for these slots, whose first names are the realm's globals;
    // what the interpreter assumes of the rest is the verifier's, below.
    let m = unsafe { Module::new(protos, main as usize, slots, slot_types) }.with_imports(imports);
    if verify {
        crate::verify::verify(&m).map_err(LoadError::Rejected)?;
    }
    // Without: the caller's (`read_verified`): the verifier accepted this module once.
    Ok(m)
}

/// The debug section: the functions' positions, sources and real names. Data a stack reads and
/// nothing runs, but bounded as the rest: every source a position names is one of the
/// section's, every count is checked against what is left before memory is reserved for it,
/// and the section ends where the file does.
pub(super) fn read_debug(bytes: &[u8], protos: &mut [Proto], lines_before: u32) -> R<()> {
    let mut r = Reader { bytes, at: 0 };
    let n = r.count(1)?;
    let mut texts = Vec::with_capacity(n);
    for _ in 0..n {
        let head = r.n()?;
        let wide = head & 1 == 1;
        let len = head >> 1;
        if len > (r.left() >> wide as usize) as u64 {
            return bad("a text longer than the file");
        }
        texts.push((wide, r.take((len as usize) << wide as usize)?));
    }
    let names = Names { atoms: Vec::new(), strings: Vec::new(), bigints: Vec::new(), texts };
    let n = r.count(2)?;
    let mut sources = Vec::with_capacity(n);
    for _ in 0..n {
        let name = r.index(names.texts.len(), "a text index past the debug section's texts")?;
        let script = match r.u8()? {
            0 => false,
            1 => true,
            _ => return bad("an unknown source flag"),
        };
        sources.push(Source::new(&names.name(name)?, script).after(lines_before));
    }
    let sources: Arc<[Source]> = sources.into();
    // The records: each function's real name, how many positions it has, and its source.
    let mut counts = Vec::with_capacity(protos.len());
    let mut before = 0usize;
    for p in protos.iter_mut() {
        let real = r.upto((names.texts.len() as u64) << 1)?;
        p.real_name = match real {
            0 => None,
            v if v & 1 == 1 => Some(member_name(&names.name((v >> 1) as usize)?, &p.name)),
            v => Some(names.name(((v >> 1) - 1) as usize)?),
        }
        .filter(|n| *n != p.name)
        .map(String::into_boxed_str);
        // A position is at least three bytes: its instruction, its line, its column.
        let n = r.count(3)?;
        if n > 0 {
            before = match r.upto(sources.len() as u64)? {
                0 => before,
                s => s as usize - 1,
            };
            if before >= sources.len() {
                return bad("a source past the sources");
            }
        }
        counts.push((n, before as u32));
    }
    // The positions, each function's in turn.
    let (mut line, mut col) = (1i64, 1i64);
    for (p, (n, own)) in protos.iter_mut().zip(counts) {
        if n > r.left() / 3 {
            return bad("a count larger than the file");
        }
        let mut positions = Vec::with_capacity(n);
        let mut pc = 0u32;
        for _ in 0..n {
            let Some(next) = pc.checked_add(r.n32()?) else { return bad("a position past 32 bits") };
            pc = next;
            let head = r.n()?;
            if head & 1 == 1 {
                if head != 1 {
                    return bad("a position of another source with a line");
                }
                let source = r.index(sources.len(), "a source past the sources")? as u32;
                positions.push(Pos { pc, source, line: r.n32()?, col: r.n32()? });
                continue;
            }
            let next = line + unzig(head >> 1);
            col = if next == line { col + r.z(-(u32::MAX as i64), u32::MAX as i64)? } else { r.n32()? as i64 };
            line = next;
            if !(0..=u32::MAX as i64).contains(&line) || !(0..=u32::MAX as i64).contains(&col) {
                return bad("a position past 32 bits");
            }
            positions.push(Pos { pc, source: own, line: line as u32, col: col as u32 });
        }
        p.sources = Some(sources.clone());
        p.positions = positions;
    }
    if r.left() != 0 {
        return bad("bytes after the debug section");
    }
    Ok(())
}
