//! The bytecode file: a compiled module as bytes (`write`), and a module from such bytes (`read`).
//!
//! (In files: this one has the format's description, the errors and the numbers' encodings;
//! `write.rs` writes a module as a file, `read.rs` reads one.)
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
//! shapes:    n, then each: n (inline slots << 1 | typed), n k, k text indices (the keys, in slot
//!            order); typed (a literal of a typed layout: docs/objects.md, "Literal layouts"): then
//!            k u8 kinds of the slots (0 any value, 1 `F64`, 2 `I32`), one of them a number's, and
//!            at most `structs::MAX_FIELDS` keys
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
//!            u8 flags: 1 it has a signature, 2 layout fields, 4 layout values;
//!            then the signature: u8 result, n, n u8 types; then the layout fields: n, then each:
//!            n its name's text index, u8 type (its kind: any value, `F64`, `I32`); then the layout values
//!            (`Proto::layout_values`), one for each layout field, each as a template's value in
//!            form 0
//!            the declared kinds (`Proto::hints`, when the flag's bit 3 says so): n, then each: n
//!            its instruction's index less the one before's, u8 the kind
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
//! typed field's name its text index and its miss offset `z`, an element's field read's
//! (`GetElemFN`) its name's text index and its last word (the slot and the kind) an `n`, `NewStruct`'s constructor as a
//! function (a `z`, as a closure's), its fields' arguments (an `n` of its two words, the second's
//! bits the high ones), its dense fields `n` and its miss offset `z`; an inlined method's guard
//! (`GuardFn`) its function (a `z`, as `NewStruct`'s) and its miss offset `z`, an inlined getter's
//! (`GuardGetter`) its name's text index, its function and its miss offset; the words of an inline
//! cache, empty in every file, are left out. A field the form does not use is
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

mod write;
mod read;

pub use self::write::*;
pub use self::read::*;

pub const MAGIC: [u8; 4] = *b"\0tsu";

/// The layout's version: changed with the layout above, or when an opcode keeps its name and
/// form but not its meaning. A change of the opcode table itself shows in its fingerprint.
/// 15: a class's layout holds up to 255 fields (it was 32), which a reader of 14 calls malformed.
/// 16: `GetElemFN` / `GetElemFNI`, an element's field read and converted in one instruction
/// (`a[i].x`), whose last AUX word, the slot and the field's kind, is written as a number.
pub const VERSION: u32 = 16;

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
