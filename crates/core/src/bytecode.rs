//! The bytecode file: a compiled module as bytes (`write`), and a module from such bytes (`read`).
//!
//! What a module holds that belongs to one process is given as data, and the reader makes it
//! again in its own: a property name is an index into the file's texts (interned when read), a
//! string constant the same (a string cell made when read, one for every function that names the
//! text, each counting it), an object literal's shape an index
//! into the file's key lists (the shape built when read). A module slot is known by its name, so
//! a file compiled for one list of globals loads into a realm that has more of them.
//!
//! `read` trusts nothing in the bytes: every number is read within its bound and never past the
//! end, every count is checked against what is left of the file before memory is reserved for
//! it, every index against its table, and the module it builds goes through the verifier
//! (`verify::verify`) before the caller sees it. With the names, strings and shapes made here,
//! nothing of the verifier's "trusted" list is left to the file.
//!
//! The layout. The first 12 bytes, the preamble and the module's length are fixed (little-endian
//! `u32`s); after them a number is a LEB128 varint (`n`), a signed one zigzag first (`z`), `u8` a
//! byte and `f64` the 8 bytes of a double, little-endian:
//!
//! ```text
//! magic "\0tsu"   version u32   opcodes u32 (the opcode table's fingerprint)
//! preamble:  length u32, then the text
//! host:      length u32, then what the module imports from its host (`imports.rs`), readable
//!            alone (`imports`): n bridges, each: its name (n bytes, then the UTF-8 bytes), n its
//!            least level; n functions, each: n its bridge, its name (as a bridge's), u8 flags (1
//!            optional, 2 a declared signature), then the signature: n parameters, each a declared
//!            type, then the result's. A declared type: u8 its code (`imports::DECLARED`), u8 the
//!            element kind of a view, u8 its flags
//! module:    u32, the length in bytes of what follows up to the debug section (texts to the
//!            code's streams); the debug section is the rest of the file, none when it ends there
//! texts:     n, then each: n (length << 1 | wide), the units: a byte each, or two (wide, little-
//!            endian)
//! shapes:    n, then each: n inline slots, n k, k text indices (the keys, in slot order)
//! slots:     n globals (how many of the first slots are the realm's), n, then each: the name's
//!            text index, u8 type (0 any value, 1 f64, 2 i32, 3 a typed function: + n its index,
//!            4 an import: + n its index in the host section)
//! constants: n, then each: n (payload << 2 | kind): 0 an int32 (the payload z), 1 a string (the
//!            payload its text index), 2 another number (payload 0, then f64), 3 undefined, null,
//!            false, true (the payload 0..=3), or a BigInt (the payload 4 + the index of its
//!            decimal text, `-` first for a negative one)
//! arrays:    n templates (the functions', in their order), then each: n values, u8 form, then:
//!            0: each value as n (payload << 2 | kind): 0 an int32 (z), 1 a decimal (z mantissa
//!               m, then u8 e: the double m / 10^e), 2 another double (payload 0, then f64), 3 a
//!               primitive (0..=3, as a constant's)
//!            1: u8 E, then each value as z m: the number m / 10^E, an int32 when it is one
//!            2: as 1, each m given as its difference from the one before (the first from 0)
//! main:      n
//! parts:     n bytes of the functions, then n of each of the code's three streams: the
//!            opcodes, the operands that are a byte, the varints; then the four parts
//! functions: n, then each:
//!            the name's text index, u8 nparams, nregs, length, rest, flags, inst_slots
//!            u8 flags: 1 it has a signature, 2 struct fields; then the signature: u8 result, n,
//!            n u8 types; then the struct fields: n, then each: n its name's text index, u8 type
//!            captured: n, then (u8 from a register, u8 index)
//!            handlers: n, then (n start, n end - start, n target, u8 register)
//!            constants: n, then n indices into the file's constants, each as z its difference
//!            from the one before plus one (the first from -1)
//!            arrays: n, its templates: the next n of the file's arrays
//!            code: n words, as the function has them; its instructions are the streams' next
//!
//! debug:     the section's own texts: n, then each as the module's (the sources' names, the
//!            real names)
//!            sources: n, then each: n its name's text, u8 1 when it is the script the file was
//!            compiled from (its lines count the preamble's: `Source::script`), else 0
//!            records: one for each of the module's functions, in their order:
//!              n its real name: 0 none (a stack shows its own), 2t + 1 a class member's: the
//!              text t, a dot and its own name (`get t.x` for a getter named `get x`), 2t + 2 the
//!              text t
//!              n its positions; with any, n its source: 0 the one of the function before it
//!              that has positions (0 for the first), s + 1 the source s
//!            positions: each function's, in their order: n instruction from the one before (0
//!            first), then n head: for one in the function's source zig(line - the line before)
//!            << 1, then its column: z from the column before when the line is the same, else n;
//!            1 for one in another source: n that source, n line, n column, which the next ones
//!            do not count from. The line and column before are those of the last position in its
//!            function's source written before it (whichever function's), 1 and 1 at first.
//! ```
//!
//! An instruction is its opcode's byte (the first stream); the fields its form says it has
//! (`opcode::form`): a register, a count, a mode, a constant or any other field of A, B or C one
//! byte (the second stream), Bx an `n` (an immediate `z`; a function a `z` of how many functions
//! before the instruction's own it is, less one: a closure is mostly of a function the compiler
//! finished right before its maker) and a jump's 24 bits a `z` (the third); then its AUX
//! words (the third stream): a jump's offset `z`, a name its text index, a key `n` (a text index
//! << 1, or a register << 1 | 1), a mode or a class's word `n`, a literal's shape its index, a
//! struct field's name its text index and its miss offset `z`; the words of an inline cache, empty
//! in every file, are left out. A field the form does not use is
//! no byte and reads as 0: the writer refuses a module where it is not 0, so a module read back
//! writes the same bytes. Nor is a return's B (`Ret`, `RetUndef`), which the verifier requires to
//! be the frame's register count: the reader takes the function's.
//!
//! The code is three streams, not each function's instructions in its record, because bytes of a
//! kind compress better together. Measured on a game bundle (607 KB of JS, 53,678 instructions):
//! the file is 426 KB either way, 266 KB under `gzip -9` against 276 KB written in the records
//! (`brotli -q 11`: 231 KB against 237 KB). A fourth stream for the names would gain 0.5 % more;
//! a stream per operand field loses 1 %, the records after the streams 0.5 %.
//!
//! What is shared is written once: the texts (a name, a string constant, a key, a function's or a
//! slot's name with the same units are one text) and the constants (by their bits, a string by
//! its text), each function naming its own by index. In the texts, the constants and the shapes
//! the 128 items the file names most come first, the most named first (their index is a byte),
//! then the rest in the order the file first names them (the writer writes the functions twice,
//! the first time to count). The templates are the functions' in their
//! order, one table of numbers for the file, and each is one function's: a file names no value
//! twice, so it makes no more values than it holds. A template's numbers are mostly decimals of
//! a few digits (a game's tables): the writer gives each template the shortest of the three
//! forms, and a number as the decimal `m / 10^e` (or the literal `m / 10^E`) only when that
//! division gives exactly its bits. For the decimal a double came from it always does when both
//! numbers are doubles exactly (|m| <= 2^53, e <= 22): the division is correctly rounded, as
//! parsing the decimal is. -0, NaN and the infinities are kept as their 8 bytes.
//!
//! A number is never written in more bytes than it needs, and the reader refuses one that is
//! (a varint whose last byte is 0), so each number has one form. The rest has more than one
//! (a text or a constant given twice, a template's number as its 8 bytes): a file the writer did
//! not write can mean the same module as one it did. The reader takes those; what a file means
//! is the module, and that is what is verified.
//!
//! The preamble is the line comments a script starts with (`split`), kept as text: what a host
//! reads of a program before it runs it (a bundler's header) is there, with no need of the
//! script. The rest of the file is the rest of the script, and a position in the script (a
//! source the file marks as the script's) counts the preamble's lines, so it is the line of the
//! whole script; a bundler's tree names its own files, whose lines no header moves. The preamble
//! keeps its place in every version of the layout, right after the three words: a tool reads it
//! (`preamble`) or puts another in its place (`with_preamble`) without an engine of the file's
//! version, and without compiling anything again.
//!
//! **The debug section** is what a stack reads and nothing runs: the sources (the files the
//! functions came from), each function's positions (`trace::Pos`: an instruction, a source, a
//! line and a column) and its real name (`Proto::real_name`). It is the file's tail, with a table
//! of texts of its own, so cutting it off (at the offset the module's length gives) takes all of
//! it and leaves a file that loads, the same one `write` makes without it; a stack then names
//! each function by its index and the instruction (`#12+34`), which the section decodes. The
//! reader takes a file with or without it.
//!
//! A function's statements are nearly always of one file, so a function names its source once and
//! a position of another (an inlined function's statement) is the exception, written whole. A
//! class member's real name is its class's name and its own (`Player.update` for `update`), so
//! the record names only the class. Measured on two game bundles (drift: 1,271 functions, 3,585
//! positions in 63 files; Ermine: 1,262, 5,081 in 73), the section is 20,929 and 25,953 bytes
//! (11,237 and 14,832 under `gzip -9`, 10,175 and 13,555 under `brotli -q 11`). Each real name
//! whole made it 35,353 and 38,138 (15,415 and 17,906 brotli), and with that a source with every
//! position 38,821 and 43,023; the positions in the records rather than a stream of their own
//! are 3 to 4 % more under brotli, a column from the one before even on another line 3 % more.
//! A position takes about 3 bytes (11,138 for drift's 3,585), and 2.4 % of them (85 and 126) are
//! of another source than their function's.
//!
//! The magic's first byte is one no source text starts with, so a host can tell a bytecode file
//! from a script by it (`is_bytecode`).

use crate::interp::SUPER_KEY_REG;
use crate::opcode::{self, Aux, Field, Layout, Op};
use crate::trace::{Pos, Source};
use crate::value::Value;
use crate::verify::VerifyError;
use crate::vm::{Handler, Module, Proto, Sig, SlotTy, Ty};
use crate::{build, rt};
use std::collections::HashMap;
use std::sync::Arc;

pub const MAGIC: [u8; 4] = *b"\0tsu";

/// The layout's version: changed with the layout above, or when an opcode keeps its name and
/// form but not its meaning. A change of the opcode table itself shows in its fingerprint.
pub const VERSION: u32 = 9;

/// The most keys and inline slots an object literal's shape has (the compiler's bound).
const LITERAL_SLOTS: u32 = 60;

/// Whether the bytes are a bytecode file's, by their first four.
pub fn is_bytecode(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC)
}

/// Whether the bytes are a bytecode file of this engine's version (its layout and its opcode
/// table): one `read` goes on to check in full, where any other is `LoadError::Version` at once.
/// What a host asks before it commits to a file it could still replace by the script.
pub fn fits(bytes: &[u8]) -> bool {
    let word = |at: usize| bytes.get(at..at + 4).map(|w| u32::from_le_bytes(w.try_into().unwrap()));
    is_bytecode(bytes) && word(4) == Some(VERSION) && word(8) == Some(opcodes())
}

/// Where the preamble's length is: after the magic, the version and the opcodes' fingerprint.
const PREAMBLE_AT: usize = 12;

/// A script as its preamble and the rest: the preamble is the lines that start with `//` at the
/// top of the script and the empty lines right after them. Comments, so the rest alone is the
/// same program.
pub fn split(script: &str) -> (&str, &str) {
    let mut at = 0;
    let mut comments = true;
    for line in script.split_inclusive('\n') {
        let text = line.trim_end_matches(['\n', '\r']);
        if comments && text.starts_with("//") {
            at += line.len();
        } else if at > 0 && text.is_empty() && line.ends_with('\n') {
            comments = false;
            at += line.len();
        } else {
            break;
        }
    }
    script.split_at(at)
}

/// The preamble of a bytecode file of any version, as the bytes it holds; `None` when the bytes
/// are not a bytecode file or end before the preamble does.
pub fn preamble(bytes: &[u8]) -> Option<&[u8]> {
    if !is_bytecode(bytes) {
        return None;
    }
    let n = u32::from_le_bytes(bytes.get(PREAMBLE_AT..PREAMBLE_AT + 4)?.try_into().unwrap()) as usize;
    bytes.get(PREAMBLE_AT + 4..)?.get(..n)
}

/// The file with `text` as its preamble in place of the one it has. The positions of the file
/// follow: they count the new preamble's lines. `None` as `preamble` gives it.
pub fn with_preamble(bytes: &[u8], text: &str) -> Option<Vec<u8>> {
    let old = preamble(bytes)?.len();
    let mut out = Vec::with_capacity(bytes.len() - old + text.len());
    out.extend_from_slice(&bytes[..PREAMBLE_AT]);
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(&bytes[PREAMBLE_AT + 4 + old..]);
    Some(out)
}

/// Why a file was not loaded.
#[derive(Debug)]
pub enum LoadError {
    /// Not a bytecode file.
    NotBytecode,
    /// A bytecode file of another layout or another opcode table: compile the source again.
    Version,
    /// The file ends early, or says something no writer writes.
    Malformed(String),
    /// A global the file's module uses that this realm does not have.
    Global(String),
    /// The verifier's reason.
    Rejected(VerifyError),
}

impl core::fmt::Display for LoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // `TSUN_ATTITUDE=1`: the engine says what it thinks of the file first. The plain message
        // follows either way, since that is the one a refusal is debugged by.
        static ATTITUDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ATTITUDE.get_or_init(|| std::env::var("TSUN_ATTITUDE").is_ok_and(|v| v == "1")) {
            f.write_str(match self {
                LoadError::NotBytecode => "B-baka, this isn't even bytecode! ",
                LoadError::Version => "This was made for some other engine. It's not like I care which. ",
                LoadError::Malformed(_) => "What did you do to this file?! ",
                LoadError::Global(_) => "I don't know that one, and I'm not going to pretend I do. ",
                LoadError::Rejected(_) => "I'm not running that. Hmph. ",
            })?;
        }
        match self {
            LoadError::NotBytecode => write!(f, "not a bytecode file"),
            LoadError::Version => write!(f, "a bytecode file of another version of the engine"),
            LoadError::Malformed(what) => write!(f, "a malformed bytecode file: {what}"),
            LoadError::Global(name) => write!(f, "the bytecode file needs the global {name}, which this engine does not have"),
            LoadError::Rejected(e) => write!(f, "bytecode verification failed: {e}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// A number that changes when the opcode table does: every opcode's name, length and form, in
/// order (FNV-1a). Bytecode of another table is another language.
pub fn opcodes() -> u32 {
    static ONCE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ONCE.get_or_init(|| {
        let mut h: u32 = 0x811c9dc5;
        let mut eat = |bytes: &[u8]| {
            for b in bytes {
                h = (h ^ *b as u32).wrapping_mul(0x01000193);
            }
        };
        for (i, name) in crate::interp::OP_NAMES.iter().enumerate() {
            eat(name.as_bytes());
            eat(&[crate::interp::OP_LEN[i]]);
            eat(format!("{:?}", crate::interp::OP_FORMS[i]).as_bytes());
        }
        h
    })
}

// ---------------------------------------------------------------------------------------------
// Numbers.

/// The powers of ten a double holds exactly: a decimal's divisor.
const POW10: [f64; 23] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22];

/// The largest mantissa of a decimal: every integer up to it is a double exactly.
const MANTISSA: i64 = 1 << 53;

fn zig(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn unzig(v: u64) -> i64 {
    (v >> 1) as i64 ^ -((v & 1) as i64)
}

/// The integer `m` (|m| <= 2^53) for which `make(m / 10^e)` has the bits `bits`, if there is one.
fn mantissa(x: f64, e: usize, bits: u64, make: impl Fn(f64) -> u64) -> Option<i64> {
    let m = (x * POW10[e]).round();
    if !(m.abs() <= MANTISSA as f64) {
        return None;
    }
    // The product is rounded: the integer is this one or a neighbour. It is tried as the reader
    // makes it, from the integer (which has no -0).
    let m = m as i64;
    [m, m - 1, m + 1].into_iter().find(|c| c.abs() <= MANTISSA && make(*c as f64 / POW10[e]) == bits)
}

/// The double as a decimal `m / 10^e` with the smallest `e`, if one gives exactly its bits.
fn decimal(x: f64) -> Option<(i64, u8)> {
    let bits = x.to_bits();
    if !x.is_finite() {
        return None;
    }
    (0..POW10.len()).find_map(|e| mantissa(x, e, bits, f64::to_bits).map(|m| (m, e as u8)))
}

/// The values as `Value::literal(m / 10^E)`, one `E` and each value's `m`, when they all are: a
/// template of numbers that are decimals of at most `E` digits (forms 1 and 2).
fn at_one_exponent(values: &[Value]) -> Option<(u8, Vec<i64>)> {
    let literal = |f: f64| Value::literal(f).bits();
    // The smallest exponent of each value; the largest of them is one for all of them.
    let mut big = 0;
    for v in values {
        if v.is_int() {
            continue;
        }
        if !v.is_double() {
            return None;
        }
        let x = v.as_double();
        if !x.is_finite() {
            return None;
        }
        big = big.max((0..POW10.len()).find(|e| mantissa(x, *e, v.bits(), literal).is_some())?);
    }
    let ms = values.iter().map(|v| mantissa(v.to_f64()?, big, v.bits(), literal)).collect::<Option<Vec<i64>>>()?;
    Some((big as u8, ms))
}

// ---------------------------------------------------------------------------------------------
// Writing.

#[derive(Default)]
struct Out {
    b: Vec<u8>,
}

impl Out {
    fn u8(&mut self, v: u8) {
        self.b.push(v);
    }

    /// A varint.
    fn n(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.b.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.b.push(v as u8);
    }

    fn len(&mut self, n: usize) {
        self.n(n as u64);
    }

    fn z(&mut self, v: i64) {
        self.n(zig(v));
    }

    fn f64(&mut self, bits: u64) {
        self.b.extend_from_slice(&bits.to_le_bytes());
    }

    /// A name of the host section: its length, then its UTF-8 bytes.
    fn name(&mut self, s: &str) {
        self.len(s.len());
        self.b.extend_from_slice(s.as_bytes());
    }

    /// A declared type (`imports::DECLARED`): its code, a view's element, its flags.
    fn declared(&mut self, t: crate::host::TypeDesc) {
        self.u8(crate::imports::code_of(t.kind).expect("a declared type"));
        if t.kind == crate::host::TypeKind::View {
            self.u8(t.elem);
        }
        self.u8(t.flags);
    }
}

/// The host section (the module comment): the bridges and the imports, self-contained.
fn host_section(imports: &crate::imports::Imports) -> Out {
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
enum Konst {
    Num(u64),
    Str(u32),
    Big(u32),
}

/// The file's tables while it is written, each item once, and how many times each is named.
#[derive(Default)]
struct Tables {
    texts: Vec<Vec<u16>>,
    text_ix: HashMap<Vec<u16>, u32>,
    text_uses: Vec<u32>,
    of_atom: HashMap<u32, u32>,
    shapes: Vec<(u32, Vec<u32>)>,
    /// Each shape's address, by its index.
    shape_at: Vec<usize>,
    shape_ix: HashMap<usize, u32>,
    shape_uses: Vec<u32>,
    consts: Vec<Konst>,
    const_ix: HashMap<Konst, u32>,
    const_uses: Vec<u32>,
}

/// The order of a table's items in the file: the 128 named most (the indices a varint holds in
/// a byte), the most named first, then the rest in the order they were first named in. Sorting
/// the rest as well gains no byte, and loses some under a compressor: items first named together
/// (a class's names) stay together.
fn by_uses(uses: &[u32]) -> Vec<usize> {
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
    fn text(&mut self, units: Vec<u16>) -> u32 {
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

    fn atom(&mut self, atom: u32) -> u32 {
        if let Some(&i) = self.of_atom.get(&atom) {
            self.text_uses[i as usize] += 1;
            return i;
        }
        let i = self.text(crate::string::wtf8_to_units(rt::atom_wtf8(atom)));
        self.of_atom.insert(atom, i);
        i
    }

    fn name(&mut self, s: &str) -> u32 {
        self.text(s.encode_utf16().collect())
    }

    fn konst(&mut self, k: Konst) -> u32 {
        let i = *self.const_ix.entry(k).or_insert_with(|| {
            self.consts.push(k);
            self.const_uses.push(0);
            self.consts.len() as u32 - 1
        });
        self.const_uses[i as usize] += 1;
        i
    }

    /// The index of an object literal's shape (the address `NewObj` holds).
    fn shape(&mut self, s: usize) -> u32 {
        let i = match self.shape_ix.get(&s) {
            Some(i) => *i,
            None => {
                let shape = s as *const rt::Shape;
                // SAFETY: the verifier saw that it is a literal's shape, which lives for good.
                let (cap, keys) = unsafe { ((*shape).inline_cap, (*shape).keys.clone()) };
                let keys = keys.iter().map(|k| self.atom(*k)).collect();
                self.shapes.push((cap, keys));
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
    fn by_use(&self) -> Tables {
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
            let (cap, keys) = &self.shapes[i];
            t.shapes.push((*cap, keys.iter().map(|k| text_of[*k as usize]).collect()));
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
struct Code {
    ops: Out,
    bytes: Out,
    nums: Out,
}

fn ty_byte(t: Ty) -> u8 {
    match t {
        Ty::Dyn => 0,
        Ty::F64 => 1,
        Ty::I32 => 2,
    }
}

/// The primitive's number (`Value::prim`'s), for a value that is one.
fn prim_index(v: Value) -> Option<u64> {
    (0..4).find(|i| Value::prim(*i as u32) == v)
}

/// A template's value in form 0.
fn element(o: &mut Out, v: Value) {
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
fn template(o: &mut Out, values: &[Value]) {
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
fn instruction(c: &mut Code, t: &mut Tables, op: Op, w: &[u32], func: usize, nregs: u8) -> Result<(), String> {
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
        // The constructor as a function index is (from this one, as `Closure`'s), the fields'
        // arguments, the dense fields, the miss.
        Aux::Struct => {
            o.z(func as i64 - 1 - w[1] as i64);
            o.n(w[2] as u64);
            o.n(w[3] as u64);
            o.z(w[4] as i32 as i64);
        }
    }
    Ok(())
}

/// The functions' records and their code's three streams, which fill the tables, and the array
/// templates in their order.
fn functions<'m>(module: &'m Module, t: &mut Tables) -> Result<(Out, Code, Vec<&'m [Value]>), String> {
    let mut arrays: Vec<&[Value]> = Vec::new();
    let mut code = Code::default();
    let mut f = Out::default();
    f.len(module.protos().len());
    for (func, p) in module.protos().iter().enumerate() {
        f.n(t.name(&p.name) as u64);
        for b in [p.nparams, p.nregs, p.length, p.rest as u8, p.flags, p.inst_slots] {
            f.u8(b);
        }
        f.u8(p.sig.is_some() as u8 | (!p.struct_fields.is_empty() as u8) << 1);
        if let Some(sig) = &p.sig {
            f.u8(ty_byte(sig.ret));
            f.len(sig.params.len());
            for ty in &sig.params {
                f.u8(ty_byte(*ty));
            }
        }
        if !p.struct_fields.is_empty() {
            f.len(p.struct_fields.len());
            for (key, ty) in &p.struct_fields {
                f.n(t.atom(*key) as u64);
                f.u8(ty_byte(*ty));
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
fn names(module: &Module, t: &mut Tables) -> Vec<u32> {
    module.slots().iter().map(|s| t.name(s)).collect()
}

/// A table of texts as the file has it: the count, then each text's length and units.
fn texts(w: &mut Out, texts: &[Vec<u16>]) {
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
fn sources_of(module: &Module) -> Result<Option<Arc<[Source]>>, String> {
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
fn main_source(positions: &[Pos]) -> u32 {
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
fn member_prefix<'r>(name: &str, real: &'r str) -> Option<&'r str> {
    let (name, real) = match (name.split_once(' '), real.split_once(' ')) {
        (Some((a, n)), Some((b, r))) if a == b && (a == "get" || a == "set") => (n, r),
        (None, None) => (name, real),
        _ => return None,
    };
    let prefix = real.strip_suffix(name)?.strip_suffix('.')?;
    (!prefix.is_empty()).then_some(prefix)
}

/// A member's real name from its prefix and the function's own name (`member_prefix` undone).
fn member_name(prefix: &str, name: &str) -> String {
    match name.split_once(' ') {
        Some((a @ ("get" | "set"), n)) => format!("{a} {prefix}.{n}"),
        _ => format!("{prefix}.{name}"),
    }
}

/// The debug section (see the module comment): the sources, each function's real name and
/// positions, with the texts they name in a table of the section's own.
fn debug_section(module: &Module, sources: &[Source]) -> Result<Out, String> {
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
    for (cap, keys) in &t.shapes {
        w.n(*cap as u64);
        w.len(keys.len());
        for k in keys {
            w.n(*k as u64);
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

// ---------------------------------------------------------------------------------------------
// Reading.

type R<T> = Result<T, LoadError>;

fn bad<T>(what: &str) -> R<T> {
    Err(LoadError::Malformed(what.to_string()))
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        if self.left() < n {
            return bad("the file ends early");
        }
        let s = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }

    fn u8(&mut self) -> R<u8> {
        match self.bytes.get(self.at) {
            Some(b) => {
                self.at += 1;
                Ok(*b)
            }
            None => bad("the file ends early"),
        }
    }

    fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn f64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    /// A varint of up to 64 bits, in no more bytes than it needs.
    fn n(&mut self) -> R<u64> {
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
    fn upto(&mut self, max: u64) -> R<u64> {
        let v = self.n()?;
        if v > max {
            return bad("a number past its field");
        }
        Ok(v)
    }

    fn n32(&mut self) -> R<u32> {
        Ok(self.upto(u32::MAX as u64)? as u32)
    }

    /// A zigzag varint in `min..=max`.
    fn z(&mut self, min: i64, max: i64) -> R<i64> {
        let v = unzig(self.n()?);
        if v < min || v > max {
            return bad("a number past its field");
        }
        Ok(v)
    }

    /// A count of items of at least `size` bytes each: no more than the file has left, so a
    /// forged count reserves no memory the file does not pay for.
    fn count(&mut self, size: usize) -> R<usize> {
        let n = self.n()?;
        if n > (self.left() / size) as u64 {
            return bad("a count larger than the file");
        }
        Ok(n as usize)
    }

    /// An index into a table of `len` items.
    fn index(&mut self, len: usize, what: &str) -> R<usize> {
        let i = self.n()?;
        if i >= len as u64 {
            return bad(what);
        }
        Ok(i as usize)
    }

    fn ty(&mut self) -> R<Ty> {
        match self.u8()? {
            0 => Ok(Ty::Dyn),
            1 => Ok(Ty::F64),
            2 => Ok(Ty::I32),
            _ => bad("an unknown type"),
        }
    }

    /// A name of the host section: UTF-8, at most `imports::NAME_MAX` bytes.
    fn name(&mut self) -> R<String> {
        let n = self.upto(crate::imports::NAME_MAX as u64)? as usize;
        match core::str::from_utf8(self.take(n)?) {
            Ok(s) => Ok(s.to_string()),
            Err(_) => bad("a name that is not UTF-8"),
        }
    }

    /// A declared type (`Out::declared`).
    fn declared(&mut self) -> R<crate::host::TypeDesc> {
        let Some(&kind) = crate::imports::DECLARED.get(self.u8()? as usize) else { return bad("an unknown declared type") };
        let elem = if kind == crate::host::TypeKind::View { self.u8()? } else { 0 };
        Ok(crate::host::TypeDesc { kind, elem, flags: self.u8()? })
    }
}

/// The host section: the bridges and the imports, checked as the verifier checks a table
/// (`Imports::check`).
fn read_host(r: &mut Reader) -> R<crate::imports::Imports> {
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
struct Names<'a> {
    texts: Vec<(bool, &'a [u8])>,
    atoms: Vec<Option<u32>>,
    /// The cells made so far, one count each that this table holds (released when it is
    /// dropped: a function that takes one takes a count of its own).
    strings: Vec<Option<Value>>,
    bigints: Vec<Option<Value>>,
}

impl Names<'_> {
    fn get(&self, ix: usize) -> R<(bool, &[u8])> {
        match self.texts.get(ix) {
            Some(t) => Ok(*t),
            None => bad("a text index past the texts"),
        }
    }

    fn units(&self, ix: usize) -> R<Vec<u16>> {
        let (wide, bytes) = self.get(ix)?;
        Ok(if wide { bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect() } else { bytes.iter().map(|b| *b as u16).collect() })
    }

    fn atom(&mut self, ix: usize) -> R<u32> {
        if let Some(Some(a)) = self.atoms.get(ix) {
            return Ok(*a);
        }
        let a = build::intern_units(&self.units(ix)?);
        self.atoms[ix] = Some(a);
        Ok(a)
    }

    /// The text as a name of the module (a function's, a slot's, the source's): UTF-8, so no
    /// lone surrogate.
    fn name(&self, ix: usize) -> R<String> {
        match String::from_utf16(&self.units(ix)?) {
            Ok(s) => Ok(s),
            Err(_) => bad("a name with a lone surrogate"),
        }
    }

    /// The BigInt constant whose decimal text this is, with a count for the caller.
    fn bigint(&mut self, ix: usize) -> R<Value> {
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
    fn string(&mut self, ix: usize) -> R<Value> {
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
struct Constants(Vec<Value>);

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
enum Pooled {
    Value(Value),
    Text(usize),
    Big(usize),
}

/// A template's value in form 0.
fn read_element(r: &mut Reader) -> R<Value> {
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
fn read_template(r: &mut Reader) -> R<Box<[Value]>> {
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
fn slot(s: u32, moved: Option<&dyn Fn(u32) -> Option<u32>>, max: u32) -> R<u32> {
    match moved {
        None => Ok(s),
        Some(to) => match to(s).filter(|s| *s <= max) {
            Some(s) => Ok(s),
            None => bad("a module slot past its field"),
        },
    }
}

/// One field of A, B or C (a byte), or 0 when the form does not use it.
fn byte_field(r: &mut Reader, f: Field, moved: Option<&dyn Fn(u32) -> Option<u32>>) -> R<u32> {
    match f {
        Field::No => Ok(0),
        Field::Slot => slot(r.u8()? as u32, moved, 0xff),
        _ => Ok(r.u8()? as u32),
    }
}

/// The most words an instruction occupies (a named property's): each takes one byte of the
/// opcodes' stream, which bounds the words a function's count may ask for.
const MOST_WORDS: usize = 7;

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

fn read_module(bytes: &[u8], globals: &[&str], verify: bool) -> R<Module> {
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
        let cap = r.n32()?;
        let k = r.count(1)?;
        if cap == 0 || cap > LITERAL_SLOTS || k as u32 > cap {
            return bad("an object literal's shape larger than the compiler makes");
        }
        let mut keys = Vec::with_capacity(k);
        for _ in 0..k {
            let key = r.index(names.texts.len(), "a text index past the texts")?;
            let key = names.atom(key)?;
            if keys.contains(&key) {
                return bad("an object literal's shape with a key twice");
            }
            keys.push(key);
        }
        shapes.push(build::literal_shape(&keys, cap));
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
        if parts & !3 != 0 {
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
        let mut struct_fields = Vec::new();
        if parts & 2 != 0 {
            let n = r.count(2)?;
            if n == 0 || n > crate::structs::MAX_FIELDS {
                return bad("a struct of no fields or of too many");
            }
            for _ in 0..n {
                let t = r.index(names.texts.len(), "a text index past the texts")?;
                struct_fields.push((names.atom(t)?, r.ty()?));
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
                Aux::Struct => {
                    let f = protos.len() as i64 - 1 - nums.z(i32::MIN as i64, i32::MAX as i64)?;
                    if !(0..=u32::MAX as i64).contains(&f) {
                        return bad("a function index past its word");
                    }
                    words[0] = f as u32;
                    words[1] = nums.n32()?;
                    words[2] = nums.n32()?;
                    words[3] = nums.z(i32::MIN as i64, i32::MAX as i64)? as i32 as u32;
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
        p.struct_fields = struct_fields.into_boxed_slice();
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
fn read_debug(bytes: &[u8], protos: &mut [Proto], lines_before: u32) -> R<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// splitmix64: a fixed stream of numbers.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
    }

    fn reader(b: &[u8]) -> Reader<'_> {
        Reader { bytes: b, at: 0 }
    }

    /// A varint reads back as written, in no more bytes than it needs; a longer form, one past 64
    /// bits, and one the file cuts are refused.
    #[test]
    fn a_number_has_one_form() {
        let mut rng = Rng(1);
        let mut numbers: Vec<u64> = vec![0, 1, 127, 128, 16383, 16384, u32::MAX as u64, u64::MAX, u64::MAX - 1, 1 << 63];
        numbers.extend((0..10_000).map(|i| rng.next() >> (i % 64)));
        for v in numbers {
            let mut o = Out::default();
            o.n(v);
            assert_eq!(o.b.len(), (64 - v.leading_zeros() as usize).max(1).div_ceil(7));
            let mut r = reader(&o.b);
            assert_eq!(r.n().unwrap(), v);
            assert_eq!(r.left(), 0);
            for cut in 0..o.b.len() {
                assert!(reader(&o.b[..cut]).n().is_err());
            }
            // The same number with a byte more: a continuation, then a zero.
            let mut longer = o.b.clone();
            *longer.last_mut().unwrap() |= 0x80;
            longer.push(0);
            assert!(reader(&longer).n().is_err(), "{v} in {} bytes", longer.len());
        }
        assert!(reader(&[0x80, 0x00]).n().is_err());
        assert!(reader(&[0xff; 9].iter().copied().chain([0x02]).collect::<Vec<_>>()).n().is_err());
        assert!(reader(&[0xff; 11]).n().is_err());
        for v in [0i64, 1, -1, i64::MAX, i64::MIN, 1 << 53, -(1 << 53)] {
            assert_eq!(unzig(zig(v)), v);
        }
    }

    /// Template values as `read_template` makes them from what `template` wrote, and the form 0
    /// of the same values: the bits of each, exactly.
    fn round_trip(values: &[Value]) -> u8 {
        let mut o = Out::default();
        template(&mut o, values);
        let mut r = reader(&o.b);
        let back = read_template(&mut r).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(r.left(), 0);
        let bits = |vs: &[Value]| vs.iter().map(|v| v.bits()).collect::<Vec<_>>();
        assert_eq!(bits(&back), bits(values));
        // The form is the byte after the count.
        let mut count = Out::default();
        count.len(values.len());
        let form = o.b[count.b.len()];
        let mut zero = Out::default();
        zero.len(values.len());
        zero.u8(0);
        for v in values {
            element(&mut zero, *v);
        }
        assert_eq!(bits(&read_template(&mut reader(&zero.b)).unwrap()), bits(values));
        form
    }

    /// Every number a template can hold survives the file bit for bit: random doubles, the
    /// denormals, the extremes, the two NaNs a constant may be, -0, the infinities, and decimals
    /// of a few digits as a bundle's tables have them (parsed as a source's literal is, then made
    /// a value as the compiler makes it).
    #[test]
    fn a_template_keeps_every_number_bit_for_bit() {
        let mut rng = Rng(7);
        let double = |f: f64| Value::number(f);
        let mut odd = vec![
            0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, f64::MIN_POSITIVE, -f64::MIN_POSITIVE, f64::EPSILON,
            9007199254740992.0, 9007199254740993.0, -9007199254740992.0, 2147483648.0, -2147483649.0, 4294967295.0, 1e21, 1e22, 1e23,
            1e-7, 1e-22, 1e-23, 1e300, 5e-324, 0.1, 0.2, 0.30000000000000004, 1.0 / 3.0, 5.0, -5.0,
        ];
        odd.extend((1..2000u64).map(f64::from_bits));
        odd.extend((1..2000u64).map(|k| f64::from_bits(0x000F_FFFF_FFFF_FFFF - k)));
        odd.extend((1..2000u64).map(|k| -f64::from_bits(k * 977)));
        let mut values: Vec<Value> = odd.iter().map(|f| double(*f)).collect();
        values.push(unsafe { Value::from_bits(f64::NAN.to_bits()) });
        values.push(unsafe { Value::from_bits(crate::value::DEFAULT_NAN) });
        values.extend([Value::UNDEFINED, Value::NULL, Value::FALSE, Value::TRUE, Value::int(0), Value::int(i32::MIN), Value::int(i32::MAX)]);
        assert_eq!(round_trip(&values), 0);
        // Random doubles (a NaN as the canonical one) and random int32s.
        let random: Vec<Value> = (0..100_000).map(|_| double(f64::from_bits(rng.next()))).collect();
        assert_eq!(round_trip(&random), 0);
        let ints: Vec<Value> = (0..20_000).map(|_| Value::int(rng.next() as i32)).collect();
        round_trip(&ints);
        // Decimals of 1 to 17 significant digits and every exponent a literal of a table has,
        // through the parser and `Value::literal` as a compiled literal's.
        let mut forms = [0; 3];
        for digits in 1..=17u32 {
            for e in 0..=12u32 {
                let decimals: Vec<Value> = (0..500)
                    .map(|_| {
                        let m = rng.next() % 10u64.pow(digits);
                        let sign = if rng.next() & 1 == 1 { "-" } else { "" };
                        let text = format!("{sign}{}e-{e}", m);
                        Value::literal(text.parse::<f64>().unwrap())
                    })
                    .collect();
                forms[round_trip(&decimals) as usize] += 1;
            }
        }
        // The bundle's kind: five decimals, a smooth curve and a table of noise.
        let curve: Vec<Value> = (0..6000).map(|i| Value::literal(format!("{:.5}", (i as f64 * 0.01).sin()).parse().unwrap())).collect();
        forms[round_trip(&curve) as usize] += 1;
        let noise: Vec<Value> = (0..6000).map(|_| Value::literal(format!("{:.5}", (rng.next() % 600_000) as f64 / 1e5 - 3.0).parse().unwrap())).collect();
        forms[round_trip(&noise) as usize] += 1;
        assert!(forms.iter().all(|n| *n > 0), "each form is used: {forms:?}");
    }

    /// A template's forms say what no writer writes: refused, never a panic.
    #[test]
    fn a_template_out_of_its_bounds_is_refused() {
        let refused = |b: &[u8]| read_template(&mut reader(b)).is_err();
        // An unknown form, an exponent past 10^22, a mantissa past 2^53, an int32 past its bits, a
        // double's payload, a double that is a pointer, an unknown primitive, more values than bytes.
        assert!(refused(&[1, 3]));
        assert!(refused(&[1, 1, 23, 0]));
        let mut big = Out::default();
        big.len(1);
        big.u8(1);
        big.u8(0);
        big.z((1 << 53) + 1);
        assert!(refused(&big.b));
        let mut int = Out::default();
        int.len(1);
        int.u8(0);
        int.n(zig(1 << 31) << 2);
        assert!(refused(&int.b));
        assert!(refused(&[1, 0, 2 | 4]));
        let mut ptr = vec![1, 0, 2];
        ptr.extend_from_slice(&0xFFF8_0000_0000_1000u64.to_le_bytes());
        assert!(refused(&ptr));
        assert!(refused(&[1, 0, 4 << 2 | 3]));
        assert!(refused(&[2, 0, 0]));
        assert!(refused(&[1, 0, 1, 23]));
    }
}
