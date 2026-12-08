//! Strings: the value type (this file), the builder (`buf`), the encodings (`wtf8`) and the
//! conversions between primitive values (`convert`).
//!
//! A string is a reference-counted heap cell; a value tags it `0xFFF9`, so it is never an
//! "object" for `Value::is_object` and property access on it takes its own path.
//!
//! ```text
//! Header   kind = KIND_STRING, a = flags (WIDE), b = log2 of the block's size in bytes when the
//!          block was sized to grow (`append`), 0 when the length gives its size, c = HASHED
//! len      u32: the length in UTF-16 code units (JS indexes a string by code unit)
//! atom     u32: the atom of the string once it was used as a property key, NO_ATOM until then;
//!          while it has none, its hash as a key of a map or a set once one was asked for
//!          (`HASHED`: `kept_hash`)
//! units    inline: a byte per unit (Latin-1), or a u16 per unit when WIDE
//! ```
//!
//! A string is wide only if one of its units is above 255, so most strings take a byte per unit.
//! Small strings come from the size classes, longer ones from a block of their own
//! (`rt::alloc_cell`). The empty string and the 256 one-unit Latin-1 strings are cells in the
//! binary (`STATIC`): every constructor here gives them for that content, so a string indexed by
//! character, split into characters or iterated allocates nothing. They are never freed: their
//! count starts at `PINNED`, which no program reaches back down from.
//!
//! A program sees strings as immutable. The one write into a string after it is made is `append`
//! (`s += x`), and only into a cell whose single count is held by the register the result
//! replaces, where nothing can observe it. No ropes: any other `+` copies both sides into a new
//! flat string.
//!
//! This module is the only code that knows the layout; the interpreter's slow paths, `print`, the
//! atoms and the compiler's constants go through it.

mod buf;
pub mod convert;
mod parse;
pub(crate) mod primitive;
mod wtf8;

pub use buf::{ConvError, StrBuf};
pub use wtf8::{units_to_utf8_lossy, units_to_wtf8, wtf8_to_units, wtf8_to_utf8_lossy};

use crate::object::{Header, KIND_STRING, incref};
use crate::rt;
use crate::value::Value;
use core::cmp::Ordering;

#[repr(C)]
pub(crate) struct Str {
    pub hdr: Header,
    pub len: u32,
    /// Its atom, or its kept hash (`HASHED`): read only through `atom_word` and `kept_hash`.
    atom: u32,
}

pub(crate) const STR_HEAD: usize = size_of::<Str>();
/// `hdr.a`: the units are u16.
const WIDE: u8 = 1;
/// `hdr.c`: the atom word holds the string's hash as a key (`keep_hash`), not an atom: the string
/// has no atom. Its atom is read through `atom_word`, given through `give_atom`.
const HASHED: u8 = 1;
pub(crate) const NO_ATOM: u32 = u32::MAX;
/// The longest string, in units (V8's limit on 64-bit).
pub const MAX_LEN: usize = (1 << 29) - 24;

/// The units of a string, borrowed.
#[derive(Clone, Copy)]
pub enum Units<'a> {
    Narrow(&'a [u8]),
    Wide(&'a [u16]),
}

impl Units<'_> {
    pub fn len(&self) -> usize {
        match self {
            Units::Narrow(b) => b.len(),
            Units::Wide(w) => w.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn at(&self, i: usize) -> u16 {
        match self {
            Units::Narrow(b) => b[i] as u16,
            Units::Wide(w) => w[i],
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The cell

fn cell_size(len: usize, wide: bool) -> usize {
    STR_HEAD + (len << wide as usize)
}

/// A new string of `len` units, not yet written, in a cell of the size the length gives. A
/// program's operation that could pass `MAX_LEN` (`concat`, `StrBuf::finish`) checks first and
/// reports it to its caller, which raises JS's RangeError; reaching it here is a bug. A large
/// block the system refuses is `vm::out_of_memory`: a string made from what is already there (a
/// substring, a conversion's text).
unsafe fn alloc(len: usize, wide: bool) -> *mut Str {
    unsafe { try_alloc(len, wide).unwrap_or_else(|| crate::vm::out_of_memory(cell_size(len, wide))) }
}

/// `alloc`, `None` when the system refuses a large block: what a program builds or joins
/// (`concat`, `append`, `StrBuf::finish`, `with_latin1`), whose maker reports `TooLong` for it,
/// JS's RangeError "Invalid string length" (V8 has no other answer for a string it cannot make).
unsafe fn try_alloc(len: usize, wide: bool) -> Option<*mut Str> {
    unsafe { try_alloc_block(len, wide, cell_size(len, wide), 0) }
}

/// A new string of `len` units in a block with room to grow (`append`): a power of two of bytes,
/// which `hdr.b` records, so that a string grown by repeated appends is copied O(log n) times.
/// `None` as `try_alloc`.
unsafe fn try_alloc_growable(len: usize, wide: bool) -> Option<*mut Str> {
    let bytes = cell_size(len, wide).next_power_of_two().max(32);
    unsafe { try_alloc_block(len, wide, bytes, bytes.trailing_zeros() as u8) }
}

unsafe fn try_alloc_block(len: usize, wide: bool, bytes: usize, log2: u8) -> Option<*mut Str> {
    if len > MAX_LEN {
        crate::vm::internal_error("internal error: a string past the length limit");
    }
    unsafe {
        let s = rt::try_alloc_string(bytes) as *mut Str;
        if s.is_null() {
            return None;
        }
        let hdr = Header { rc: 1, kind: KIND_STRING, a: if wide { WIDE } else { 0 }, b: log2, c: 0 };
        s.write(Str { hdr, len: len as u32, atom: NO_ATOM });
        Some(s)
    }
}

/// The bytes of the block `s` occupies, as it was allocated.
#[inline(always)]
unsafe fn block_size(s: *const Str) -> usize {
    unsafe {
        match (*s).hdr.b {
            0 => cell_size(len(s), is_wide(s)),
            log2 => 1 << log2,
        }
    }
}

/// The units the block of `s` has room for: up to its size class's end for a cell the length
/// sized (the class, and so `free`, stays the same while the length grows within it).
#[inline]
unsafe fn capacity(s: *const Str) -> usize {
    unsafe {
        let bytes = match (*s).hdr.b {
            0 => rt::cell_room(cell_size(len(s), is_wide(s))),
            log2 => 1 << log2,
        };
        (bytes - STR_HEAD) >> is_wide(s) as usize
    }
}

/// Called by `free_object` when the count reaches zero. Out of line: inlined, it made the
/// release of every object slower (N-body +3%).
#[inline(never)]
pub(crate) unsafe fn free(h: *mut Header) {
    unsafe {
        debug_assert!(!is_static(h as *const Str), "a static string's count reached zero");
        rt::free_string(h as *mut u8, block_size(h as *const Str));
    }
}

#[inline(always)]
unsafe fn is_wide(s: *const Str) -> bool {
    unsafe { (*s).hdr.a & WIDE != 0 }
}

#[inline(always)]
unsafe fn data(s: *const Str) -> *mut u8 {
    unsafe { (s as *mut u8).add(STR_HEAD) }
}

#[inline(always)]
pub(crate) unsafe fn len(s: *const Str) -> usize {
    unsafe { (*s).len as usize }
}

/// The unit at `i`, when the string has one there.
#[inline(always)]
pub(crate) unsafe fn unit_at(s: *const Str, i: u32) -> Option<u16> {
    unsafe {
        if i >= (*s).len {
            return None;
        }
        Some(if is_wide(s) { *(data(s) as *const u16).add(i as usize) } else { *data(s).add(i as usize) as u16 })
    }
}

/// The units, borrowed for as long as the caller keeps the string alive.
#[inline]
pub(crate) unsafe fn units<'a>(s: *const Str) -> Units<'a> {
    unsafe {
        let n = len(s);
        if is_wide(s) {
            Units::Wide(core::slice::from_raw_parts(data(s) as *const u16, n))
        } else {
            Units::Narrow(core::slice::from_raw_parts(data(s), n))
        }
    }
}

/// Copies `src` into `dst` from unit `at`. A wide source goes only into a wide string.
unsafe fn write(dst: *mut Str, at: usize, src: Units) {
    unsafe {
        match (is_wide(dst), src) {
            (false, Units::Narrow(b)) => core::ptr::copy_nonoverlapping(b.as_ptr(), data(dst).add(at), b.len()),
            (true, Units::Wide(w)) => core::ptr::copy_nonoverlapping(w.as_ptr(), (data(dst) as *mut u16).add(at), w.len()),
            (true, Units::Narrow(b)) => {
                let d = (data(dst) as *mut u16).add(at);
                for (i, c) in b.iter().enumerate() {
                    *d.add(i) = *c as u16;
                }
            }
            (false, Units::Wide(_)) => unreachable!("a wide string copied into a narrow one"),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The strings in the binary: the 256 one-unit Latin-1 strings, then the empty string.

/// A string cell with room for one unit.
#[repr(C, align(8))]
struct Static {
    s: Str,
    unit: [u8; 8],
}

const _: () = assert!(core::mem::offset_of!(Static, unit) == STR_HEAD);

/// The count a static string starts with: no program holds 2^31 values, so it never comes back
/// down to 0 (a static string is never freed) or to 1 (`append` never writes into one).
const PINNED: u32 = 1 << 31;
const EMPTY: usize = 256;
const STATICS: usize = 257;

static mut STATIC: [Static; STATICS] = {
    const HDR: Header = Header { rc: PINNED, kind: KIND_STRING, a: 0, b: 0, c: 0 };
    let mut t = [const { Static { s: Str { hdr: HDR, len: 1, atom: NO_ATOM }, unit: [0; 8] } }; STATICS];
    let mut i = 0;
    while i < EMPTY {
        t[i].unit[0] = i as u8;
        i += 1;
    }
    t[EMPTY].s.len = 0;
    t
};

/// Whether `s` is one of the strings in the binary.
fn is_static(s: *const Str) -> bool {
    (s as usize).wrapping_sub(&raw const STATIC as usize) < size_of::<[Static; STATICS]>()
}

/// Static string `i`, owned: with one more count.
#[inline(always)]
fn static_string(i: usize) -> Value {
    debug_assert!(i < STATICS);
    unsafe {
        let s = (&raw mut STATIC as *mut Static).add(i) as *mut Str;
        (*s).hdr.rc += 1;
        Value::string(s as *const Header)
    }
}

// ---------------------------------------------------------------------------------------------
// Making strings. Each returns an owned value.

/// The empty string.
pub(crate) fn empty() -> Value {
    static_string(EMPTY)
}

/// The string of one code unit: a static string for a Latin-1 unit. Everything that makes a
/// one-unit string comes here (directly or through `from_latin1` / `from_units`).
#[inline]
pub(crate) fn unit(c: u16) -> Value {
    if c <= 0xff {
        return static_string(c as usize);
    }
    unsafe {
        let s = alloc(1, true);
        *(data(s) as *mut u16) = c;
        Value::string(s as *const Header)
    }
}

pub(crate) fn from_latin1(b: &[u8]) -> Value {
    try_from_latin1(b).unwrap_or_else(|| crate::vm::out_of_memory(cell_size(b.len(), false)))
}

/// `from_latin1`, `None` when the system refuses a large block (`try_alloc`).
pub(crate) fn try_from_latin1(b: &[u8]) -> Option<Value> {
    Some(match b.len() {
        0 => empty(),
        1 => static_string(b[0] as usize),
        n => unsafe {
            let s = try_alloc(n, false)?;
            write(s, 0, Units::Narrow(b));
            Value::string(s as *const Header)
        },
    })
}

/// From UTF-16 code units (lone surrogates included); narrow when every unit fits a byte.
pub(crate) fn from_units(u: &[u16]) -> Value {
    try_from_units(u).unwrap_or_else(|| crate::vm::out_of_memory(cell_size(u.len(), true)))
}

/// `from_units`, `None` when the system refuses a large block (`try_alloc`).
pub(crate) fn try_from_units(u: &[u16]) -> Option<Value> {
    match u.len() {
        0 => return Some(empty()),
        1 => return Some(unit(u[0])),
        _ => {}
    }
    unsafe {
        let wide = u.iter().any(|c| *c > 0xff);
        let s = try_alloc(u.len(), wide)?;
        if wide {
            write(s, 0, Units::Wide(u));
        } else {
            let d = data(s);
            for (i, c) in u.iter().enumerate() {
                *d.add(i) = *c as u8;
            }
        }
        Some(Value::string(s as *const Header))
    }
}

pub(crate) fn from_str(s: &str) -> Value {
    if s.is_ascii() { from_latin1(s.as_bytes()) } else { from_units(&s.encode_utf16().collect::<Vec<_>>()) }
}

/// From generalised UTF-8, the form of the atoms.
pub(crate) fn from_wtf8(b: &[u8]) -> Value {
    if b.is_ascii() { from_latin1(b) } else { from_units(&wtf8_to_units(b)) }
}

/// The string of the atom `id` named `name`, which already knows its atom.
pub(crate) fn from_atom(id: u32, name: &[u8]) -> Value {
    let v = from_wtf8(name);
    unsafe { give_atom(v.ptr(), id) };
    v
}

/// A Latin-1 string of `n` units that `fill` writes (into zeroed units): a builtin that knows
/// its result's length builds it in place, with no buffer to copy from. `n <= MAX_LEN`. `None`
/// when the system refuses a large block (`try_alloc`), with `fill` not called.
pub(crate) fn with_latin1(n: usize, fill: impl FnOnce(&mut [u8])) -> Option<Value> {
    if n <= 1 {
        let mut b = [0u8; 1];
        fill(&mut b[..n]);
        return Some(from_latin1(&b[..n]));
    }
    unsafe {
        let s = try_alloc(n, false)?;
        core::ptr::write_bytes(data(s), 0, n);
        fill(core::slice::from_raw_parts_mut(data(s), n));
        Some(Value::string(s as *const Header))
    }
}

/// The one-unit string at `i` (`i < len`).
pub(crate) unsafe fn unit_string(s: *const Str, i: usize) -> Value {
    unsafe { unit(units(s).at(i)) }
}

/// Units `from..to` of a string (`from <= to <= len`); the string itself when that is all of it.
pub(crate) unsafe fn substring(s: *const Str, from: usize, to: usize) -> Value {
    unsafe {
        if from == 0 && to == len(s) {
            let v = Value::string(s as *const Header);
            incref(v);
            return v;
        }
        match units(s) {
            Units::Narrow(b) => from_latin1(&b[from..to]),
            Units::Wide(w) => from_units(&w[from..to]),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Operations

/// Same units. The cells answer first: the same cell, different lengths, or two atoms (an atom
/// names one content, whatever the width of the string that got it). Inlined into `===`'s slow
/// path, which compares characters and tokens in a loop: a call less per comparison.
#[inline(always)]
pub(crate) unsafe fn equals(a: *const Str, b: *const Str) -> bool {
    unsafe {
        if a == b {
            return true;
        }
        let n = len(a);
        if n != len(b) {
            return false;
        }
        // Two atoms, or two kept hashes that differ, answer; an atom and a hash, or two equal
        // hashes, say nothing.
        let (x, y) = ((*a).atom, (*b).atom);
        if x != NO_ATOM && y != NO_ATOM {
            match ((*a).hdr.c & HASHED, (*b).hdr.c & HASHED) {
                (0, 0) => return x == y,
                (HASHED, HASHED) if x != y => return false,
                _ => {}
            }
        }
        match (is_wide(a), is_wide(b)) {
            (false, false) => bytes_eq(units_bytes(a, n), units_bytes(b, n)),
            (true, true) => bytes_eq(units_bytes(a, 2 * n), units_bytes(b, 2 * n)),
            _ => {
                let (x, y) = (units(a), units(b));
                (0..n).all(|i| x.at(i) == y.at(i))
            }
        }
    }
}

/// The first `n` bytes of a string's units.
#[inline(always)]
unsafe fn units_bytes<'a>(s: *const Str, n: usize) -> &'a [u8] {
    unsafe { core::slice::from_raw_parts(data(s), n) }
}

#[inline(always)]
fn read8(p: *const u8) -> u64 {
    unsafe { (p as *const u64).read_unaligned() }
}

#[inline(always)]
fn read4(p: *const u8) -> u32 {
    unsafe { (p as *const u32).read_unaligned() }
}

#[inline(always)]
fn read16(p: *const u8) -> u128 {
    unsafe { (p as *const u128).read_unaligned() }
}

/// Byte slices equal. Up to 32 bytes inline, in at most two overlapping compares of words (of 16
/// bytes past 16): the strings that are compared most (keys, characters, short tokens, the names
/// a map is keyed by) are short, and a call of the C library's `memcmp` costs more than comparing
/// them.
#[inline(always)]
pub(crate) fn bytes_eq(a: &[u8], b: &[u8]) -> bool {
    let n = a.len();
    if n != b.len() {
        return false;
    }
    let (p, q) = (a.as_ptr(), b.as_ptr());
    unsafe {
        if n >= 8 {
            if n > 16 {
                if n > 32 {
                    return a == b;
                }
                return read16(p) == read16(q) && read16(p.add(n - 16)) == read16(q.add(n - 16));
            }
            read8(p) == read8(q) && read8(p.add(n - 8)) == read8(q.add(n - 8))
        } else if n >= 4 {
            read4(p) == read4(q) && read4(p.add(n - 4)) == read4(q.add(n - 4))
        } else {
            (0..n).all(|i| *p.add(i) == *q.add(i))
        }
    }
}

/// The order of `<` on strings: code unit by code unit, a prefix first.
pub(crate) unsafe fn compare(a: *const Str, b: *const Str) -> Ordering {
    unsafe {
        if a == b {
            return Ordering::Equal;
        }
        match (units(a), units(b)) {
            (Units::Narrow(x), Units::Narrow(y)) => {
                // Short strings in a loop: `memcmp` is a call for a byte or two.
                let n = x.len().min(y.len());
                if n > 16 {
                    return x.cmp(y);
                }
                for i in 0..n {
                    if x[i] != y[i] {
                        return x[i].cmp(&y[i]);
                    }
                }
                x.len().cmp(&y.len())
            }
            (Units::Wide(x), Units::Wide(y)) => x.cmp(y),
            (x, y) => {
                for i in 0..x.len().min(y.len()) {
                    match x.at(i).cmp(&y.at(i)) {
                        Ordering::Equal => {}
                        o => return o,
                    }
                }
                x.len().cmp(&y.len())
            }
        }
    }
}

/// `a + b`: a new flat string, or the other one when either is empty; `TooLong` when it would
/// be longer than `MAX_LEN` (JS's RangeError, which the caller raises).
pub(crate) unsafe fn concat2(a: *const Str, b: *const Str) -> Result<Value, ConvError> {
    unsafe {
        let (la, lb) = (len(a), len(b));
        if la == 0 || lb == 0 {
            let v = Value::string(if la == 0 { b } else { a } as *const Header);
            incref(v);
            return Ok(v);
        }
        if la + lb > MAX_LEN {
            return Err(ConvError::TooLong);
        }
        let s = try_alloc(la + lb, is_wide(a) || is_wide(b)).ok_or(ConvError::TooLong)?;
        write(s, 0, units(a));
        write(s, la, units(b));
        Ok(Value::string(s as *const Header))
    }
}

/// `a + b` whose result replaces `a` in the register that holds it (`s += x`, `s = s + x`). When
/// that register has the only count of `a`, nothing else can see `a`, so `b`'s units are written
/// after `a`'s in `a`'s own cell if its block has room; otherwise the result is a new string in a
/// block with room to grow, so that the next append of a loop is in place. A string someone else
/// holds (a constant, an atom's string, a static one, a copy in another register or a property)
/// has a count above 1 and is never written. The result is owned: when it is `a` itself, with one
/// more count, which the register's write gives back.
pub(crate) unsafe fn append(a: *mut Str, b: *const Str) -> Result<Value, ConvError> {
    unsafe {
        let (la, lb) = (len(a), len(b));
        if la == 0 || lb == 0 {
            return concat2(a, b);
        }
        let n = la + lb;
        if n > MAX_LEN {
            return Err(ConvError::TooLong);
        }
        let wide = is_wide(a) || is_wide(b);
        if (*a).hdr.rc == 1 && !core::ptr::eq(a, b) && wide == is_wide(a) && n <= capacity(a) {
            debug_assert!(!is_static(a));
            write(a, la, units(b));
            (*a).len = n as u32;
            // Other content, so another name and another hash: the atom is found again if it is
            // used as a key, the hash computed again.
            (*a).atom = NO_ATOM;
            (*a).hdr.c &= !HASHED;
            (*a).hdr.rc += 1;
            return Ok(Value::string(a as *const Header));
        }
        let s = try_alloc_growable(n, wide).ok_or(ConvError::TooLong)?;
        write(s, 0, units(a));
        write(s, la, units(b));
        Ok(Value::string(s as *const Header))
    }
}

/// Strings concatenated: one new string, or the one part that is not empty; `TooLong` when it
/// would be longer than `MAX_LEN`. The parts are strings already (a conversion that can run JS
/// comes first: `convert::concat`).
pub(crate) unsafe fn concat(parts: &[Value]) -> Result<Value, ConvError> {
    unsafe {
        let mut n = 0;
        let mut wide = false;
        let mut last = None;
        let mut nonempty = 0;
        for &p in parts {
            debug_assert!(p.is_string());
            let l = len(p.ptr());
            if l > 0 {
                nonempty += 1;
                last = Some(p);
            }
            n += l;
            wide |= is_wide(p.ptr());
        }
        if nonempty <= 1 {
            return Ok(match last {
                Some(p) => {
                    incref(p);
                    p
                }
                None => empty(),
            });
        }
        if n > MAX_LEN {
            return Err(ConvError::TooLong);
        }
        let s = try_alloc(n, wide).ok_or(ConvError::TooLong)?;
        let mut at = 0;
        for &p in parts {
            write(s, at, units(p.ptr()));
            at += len(p.ptr());
        }
        Ok(Value::string(s as *const Header))
    }
}

// ---------------------------------------------------------------------------------------------
// Atoms

/// The atom of a name given as code units: the same atom a string with these units gets.
pub(crate) fn intern_units(u: &[u16]) -> u32 {
    rt::intern_wtf8(&units_to_wtf8(Units::Wide(u)))
}

/// The atom of the string as a key for a read: its atom if its name was ever interned
/// (`rt::find_wtf8`), remembered once found; `None` when no object can have the property. An
/// ASCII string is its own WTF-8 and is looked up in place.
pub(crate) unsafe fn find_atom(s: *mut Str) -> Option<u32> {
    unsafe {
        let atom = atom_word(s);
        if atom != NO_ATOM {
            return Some(atom);
        }
        let found = match units(s) {
            Units::Narrow(b) if b.is_ascii() => rt::find_wtf8(b),
            u => rt::find_wtf8(&units_to_wtf8(u)),
        };
        if let Some(atom) = found {
            give_atom(s, atom);
        }
        found
    }
}

/// The atom of the string as a property key: interned on first use, then remembered.
pub(crate) unsafe fn atom_of(s: *mut Str) -> u32 {
    unsafe {
        if atom_word(s) == NO_ATOM {
            let atom = match units(s) {
                Units::Narrow(b) if b.is_ascii() => rt::intern_wtf8(b),
                u => rt::intern_wtf8(&units_to_wtf8(u)),
            };
            give_atom(s, atom);
        }
        (*s).atom
    }
}

/// The string's atom, `NO_ATOM` when it has none (its atom word may hold its hash then).
#[inline(always)]
unsafe fn atom_word(s: *const Str) -> u32 {
    unsafe { if (*s).hdr.c & HASHED != 0 { NO_ATOM } else { (*s).atom } }
}

/// Gives the string its atom, in place of the hash it may keep.
#[inline(always)]
unsafe fn give_atom(s: *mut Str, atom: u32) {
    unsafe {
        (*s).hdr.c &= !HASHED;
        (*s).atom = atom;
    }
}

/// The hash the string keeps as a key of a map or a set (`keep_hash`), if it keeps one.
#[inline(always)]
pub(crate) unsafe fn kept_hash(s: *const Str) -> Option<u32> {
    unsafe { ((*s).hdr.c & HASHED != 0).then(|| (*s).atom) }
}

/// Keeps `h`, the string's hash as a key of a map or a set (`Handle::same_value_zero_hash`), in
/// its atom word while it has no atom: a key looked up again is not hashed again. A string with
/// an atom keeps none, and getting one later (`find_atom`, `atom_of`) or new units (`append`)
/// drops it. The cell is the program's string all the same: its content, its equality and its
/// atom read as before.
#[inline(always)]
pub(crate) unsafe fn keep_hash(s: *mut Str, h: u32) {
    unsafe {
        if (*s).atom == NO_ATOM {
            (*s).atom = h;
            (*s).hdr.c |= HASHED;
        }
    }
}

pub(crate) unsafe fn to_utf8_lossy(s: *const Str) -> String {
    unsafe { units_to_utf8_lossy(units(s)) }
}
