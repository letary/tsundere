//! An example of use, not an API of the engine: the packed form of a host's values (the format a
//! runtime of the LeCodes platform hands its hosts, `packed.h` there), decoded into JS through a
//! [`Builder`] in one build and encoded from JS through [`Value::walk`] in one walk. The format is
//! the host's; the engine knows nothing of it. `examples/packed/main.rs` measures both, and the
//! crate's tests (`tests/embed.rs`) hold them to a round trip.
//!
//! Little-endian. A value is a tag byte and what follows it:
//!
//! ```text
//! 0 null        1 false        2 true
//! 3 int32       i32
//! 4 double      f64
//! 5 string      u32 byte count, UTF-8
//! 6 bytes       u32 byte count, the bytes (a Uint8Array in JS)
//! 7 array       u32 element count, the elements
//! 8 object      u32 member count, the members: a key, then the value
//! ```
//!
//! A key is a u32 number. The first time a key appears it has the next number (0, 1, 2 ... in the
//! order of first appearance in the buffer) and its text follows (u32 byte count, UTF-8); every
//! later appearance is the number alone, so a list of a thousand objects of one shape spells its
//! keys once. What is not data (undefined, a function, a symbol) is written as null.

#![allow(dead_code)]

use std::collections::HashMap;
use tsundere_vm::{BuildError, BuildFailed, Builder, Context, Name, TypedArrayKind, Value, Visit, WalkError};

pub const NULL: u8 = 0;
pub const FALSE: u8 = 1;
pub const TRUE: u8 = 2;
pub const INT: u8 = 3;
pub const DOUBLE: u8 = 4;
pub const STRING: u8 = 5;
pub const BYTES: u8 = 6;
pub const ARRAY: u8 = 7;
pub const OBJECT: u8 = 8;

/// The deepest a buffer nests (`packed.h`'s limit).
pub const DEPTH: usize = 256;

/// Why bytes are no packed value.
#[derive(Debug, PartialEq, Eq)]
pub enum Bad {
    /// The buffer ends inside a value.
    Short,
    /// A tag that does not exist.
    Tag(u8),
    /// A key's number that was not defined.
    Key(u32),
    /// A count past what the rest of the buffer can hold.
    Count,
    /// Text that is no UTF-8.
    Text,
    /// Bytes after the value.
    Trailing,
    /// The builder refused an event (its `BuildError` says why).
    Build,
}

impl From<BuildFailed> for Bad {
    fn from(_: BuildFailed) -> Bad {
        Bad::Build
    }
}

/// The bytes, read from the front.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Bad> {
        if self.bytes.len() < n {
            return Err(Bad::Short);
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, Bad> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, Bad> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, Bad> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn span(&mut self) -> Result<&'a [u8], Bad> {
        let n = self.u32()? as usize;
        self.take(n)
    }

    fn text(&mut self) -> Result<&'a str, Bad> {
        core::str::from_utf8(self.span()?).map_err(|_| Bad::Text)
    }
}

/// The JS value of a packed buffer, made in one build by a flat loop over its bytes: a stack of
/// the counts still to read of the containers open, no recursion. `names` is the buffer's key
/// table, emptied first (a caller keeps it to reuse its room).
pub fn decode<'e>(ctx: &Context<'e>, bytes: &[u8], names: &mut Vec<Name>) -> Result<Value<'e>, BuildError<'e, Bad>> {
    names.clear();
    ctx.build(|b| decode_into(b, bytes, names))
}

/// The events of a packed buffer, given to `b`: the driver `decode` builds with.
pub fn decode_into(b: &mut Builder<'_, '_>, bytes: &[u8], names: &mut Vec<Name>) -> Result<(), Bad> {
    b.limit_depth(DEPTH);
    let mut r = Reader { bytes };
    // Each open container's members or elements still to read, and whether it is an object.
    let mut open: Vec<(u32, bool)> = Vec::new();
    loop {
        while let Some(&(0, _)) = open.last() {
            open.pop();
            b.end()?;
        }
        match open.last_mut() {
            None if b.is_done() => break,
            None => {}
            Some((left, object)) => {
                *left -= 1;
                if *object {
                    let k = r.u32()?;
                    let name = match names.get(k as usize) {
                        Some(&name) => name,
                        None if k as usize == names.len() => {
                            let name = b.name(r.text()?);
                            names.push(name);
                            name
                        }
                        None => return Err(Bad::Key(k)),
                    };
                    b.key(name)?;
                }
            }
        }
        match r.u8()? {
            NULL => b.null()?,
            FALSE => b.bool(false)?,
            TRUE => b.bool(true)?,
            INT => b.int(r.u32()? as i32)?,
            DOUBLE => b.number(f64::from_bits(r.u64()?))?,
            STRING => b.string(r.text()?)?,
            BYTES => b.bytes(Some(TypedArrayKind::Uint8), r.span()?)?,
            ARRAY => {
                let n = r.u32()?;
                // An element is a byte at least.
                if n as usize > r.bytes.len() {
                    return Err(Bad::Count);
                }
                b.array(n)?;
                open.push((n, false));
            }
            OBJECT => {
                let n = r.u32()?;
                // A member is five bytes at least.
                if n as usize > r.bytes.len() / 5 {
                    return Err(Bad::Count);
                }
                b.object()?;
                open.push((n, true));
            }
            tag => return Err(Bad::Tag(tag)),
        }
    }
    if !r.bytes.is_empty() {
        return Err(Bad::Trailing);
    }
    Ok(())
}

/// FxHash, for the encoder's table of keys: a key is looked up for every member written, and
/// SipHash would cost more than the walk.
#[derive(Default)]
struct Fx(u64);

impl core::hash::Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.write_u64(u64::from_le_bytes(*w));
        }
        let mut tail = [0u8; 8];
        tail[..rest.len()].copy_from_slice(rest);
        self.write_u64(u64::from_le_bytes(tail) ^ bytes.len() as u64);
    }

    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x51_7C_C1_B7_27_22_0A_95);
    }
}

/// The packed form of a JS value, appended to `out`, read in one walk. A number that is an int32
/// (and not -0) is written as one; a typed array or an ArrayBuffer as its bytes.
pub fn encode<'e>(ctx: &Context<'e>, v: &Value<'e>, out: &mut Vec<u8>) -> Result<(), WalkError<'e, ()>> {
    let mut keys: HashMap<String, u32, core::hash::BuildHasherDefault<Fx>> = HashMap::default();
    // Per open container: where an object's count is to be written and its members so far, or
    // `None` for an array (whose count the walk gives first).
    let mut open: Vec<Option<(usize, u32)>> = Vec::new();
    v.walk(ctx, |x| {
        match x {
            Visit::Key(k) => {
                if let Some(Some((_, n))) = open.last_mut() {
                    *n += 1;
                }
                match keys.get(k) {
                    Some(&i) => out.extend_from_slice(&i.to_le_bytes()),
                    None => {
                        let i = keys.len() as u32;
                        keys.insert(k.to_owned(), i);
                        out.extend_from_slice(&i.to_le_bytes());
                        text(out, k.as_bytes());
                    }
                }
                return Ok(());
            }
            Visit::End => {
                if let Some(Some((at, n))) = open.pop() {
                    out[at..at + 4].copy_from_slice(&n.to_le_bytes());
                }
                return Ok(());
            }
            _ => {}
        }
        match x {
            Visit::Bool(false) => out.push(FALSE),
            Visit::Bool(true) => out.push(TRUE),
            Visit::Number(n) if n == n as i32 as f64 && !(n == 0.0 && n.is_sign_negative()) => {
                out.push(INT);
                out.extend_from_slice(&(n as i32).to_le_bytes());
            }
            Visit::Number(n) => {
                out.push(DOUBLE);
                out.extend_from_slice(&n.to_bits().to_le_bytes());
            }
            Visit::String(s) => {
                out.push(STRING);
                text(out, s.as_bytes());
            }
            Visit::Bytes(_, bytes) => {
                out.push(BYTES);
                text(out, bytes);
            }
            Visit::Array(n) => {
                out.push(ARRAY);
                out.extend_from_slice(&n.to_le_bytes());
                open.push(None);
            }
            Visit::Object => {
                out.push(OBJECT);
                open.push(Some((out.len(), 0)));
                out.extend_from_slice(&[0; 4]);
            }
            // Null, and what is not data.
            _ => out.push(NULL),
        }
        Ok(())
    })
}

/// A count and the bytes.
fn text(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// The same value made through the calls that make a container each (`Context::array_of`,
/// `Context::object_of`, `Context::string`), one entry into the engine per container and string:
/// what a decoder does without a build. Recursive.
pub fn decode_by_containers<'e>(ctx: &Context<'e>, bytes: &[u8], names: &mut Vec<Name>) -> Result<Value<'e>, Bad> {
    names.clear();
    let mut r = Reader { bytes };
    let v = by_containers(ctx, &mut r, names, 0)?;
    if !r.bytes.is_empty() {
        return Err(Bad::Trailing);
    }
    Ok(v)
}

fn by_containers<'e>(ctx: &Context<'e>, r: &mut Reader<'_>, names: &mut Vec<Name>, depth: usize) -> Result<Value<'e>, Bad> {
    if depth > DEPTH {
        return Err(Bad::Count);
    }
    Ok(match r.u8()? {
        NULL => Value::null(),
        FALSE => false.into(),
        TRUE => true.into(),
        INT => (r.u32()? as i32).into(),
        DOUBLE => f64::from_bits(r.u64()?).into(),
        STRING => ctx.string(r.text()?).map_err(|_| Bad::Build)?,
        BYTES => ctx.typed_array(TypedArrayKind::Uint8, r.span()?).map_err(|_| Bad::Build)?,
        ARRAY => {
            let n = r.u32()?;
            if n as usize > r.bytes.len() {
                return Err(Bad::Count);
            }
            let items = (0..n).map(|_| by_containers(ctx, r, names, depth + 1)).collect::<Result<Vec<_>, _>>()?;
            ctx.array_of(items)
        }
        OBJECT => {
            let n = r.u32()?;
            if n as usize > r.bytes.len() / 5 {
                return Err(Bad::Count);
            }
            let mut members = Vec::with_capacity(n as usize);
            for _ in 0..n {
                let k = r.u32()?;
                let name = match names.get(k as usize) {
                    Some(&name) => name,
                    None if k as usize == names.len() => {
                        let name = ctx.name(r.text()?);
                        names.push(name);
                        name
                    }
                    None => return Err(Bad::Key(k)),
                };
                members.push((name, by_containers(ctx, r, names, depth + 1)?));
            }
            ctx.object_of(members).map_err(|_| Bad::Build)?
        }
        tag => return Err(Bad::Tag(tag)),
    })
}
