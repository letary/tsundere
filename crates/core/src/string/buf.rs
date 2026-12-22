//! A string under construction (`StrBuf`): Latin-1 until a wider unit arrives. What the
//! conversions and the builtins build a string of many parts with; `finish` makes the string.

use super::{MAX_LEN, Units, try_from_latin1, try_from_units};
use crate::value::Value;

/// Why a conversion or a concatenation made no string: the result would pass `MAX_LEN`, or the
/// system refused the memory for it (JS's RangeError "Invalid string length"), or the conversion
/// nested deeper than the native stack budget allows (an array inside an array ...: JS's
/// RangeError "Maximum call stack size exceeded"). The caller has the VM and raises it
/// (`Vm::throw_conv`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvError {
    TooLong,
    TooDeep,
}

#[derive(Clone)]
enum Buf {
    Narrow(Vec<u8>),
    Wide(Vec<u16>),
}

/// A string being built. It knows its limit as it grows: once a push would pass it, or the system
/// refuses the memory to grow it, the buffer stops growing and stays failed (`is_over`), so a
/// long join gives up at the limit instead of building everything first. Pushes cannot fail on
/// their own; `finish` and the `Cx` methods that fill a builder report the failure.
#[derive(Clone)]
pub struct StrBuf {
    buf: Buf,
    limit: usize,
    over: bool,
}

impl Default for StrBuf {
    fn default() -> StrBuf {
        StrBuf::with_limit(MAX_LEN)
    }
}

impl StrBuf {
    /// A builder that fails past `limit` units (`describe` uses a small one: a message needs
    /// only the start of a value).
    pub(crate) fn with_limit(limit: usize) -> StrBuf {
        StrBuf { buf: Buf::Narrow(Vec::new()), limit, over: false }
    }

    /// Whether `n` more units fit, the buffer grown for them; marks the builder failed when they
    /// do not, past the limit or past the memory the system gives (`grow`).
    #[inline]
    fn room(&mut self, n: usize) -> bool {
        if !self.over && (self.len() + n > self.limit || self.spare() < n && !self.grow(n)) {
            self.over = true;
        }
        !self.over
    }

    /// The units the buffer has room for without growing.
    #[inline(always)]
    fn spare(&self) -> usize {
        match &self.buf {
            Buf::Narrow(v) => v.capacity() - v.len(),
            Buf::Wide(w) => w.capacity() - w.len(),
        }
    }

    /// Grows the buffer for `n` more units as a push would (doubling), or answers false when the
    /// system refuses the memory: a string a program builds is never the end of the process.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, n: usize) -> bool {
        match &mut self.buf {
            Buf::Narrow(v) => v.try_reserve(n).is_ok(),
            Buf::Wide(w) => w.try_reserve(n).is_ok(),
        }
    }

    /// An empty builder whose Latin-1 bytes go in `v` (emptied), with the room it has: a writer
    /// that keeps its buffer from one string to the next (`native::cx_json`).
    pub(crate) fn over_bytes(mut v: Vec<u8>) -> StrBuf {
        v.clear();
        StrBuf { buf: Buf::Narrow(v), limit: MAX_LEN, over: false }
    }

    /// The bytes of a Latin-1 builder, taken out of it (it is left empty); `None` when it is wide.
    pub(crate) fn take_bytes(&mut self) -> Option<Vec<u8>> {
        match &mut self.buf {
            Buf::Narrow(v) => Some(core::mem::take(v)),
            Buf::Wide(_) => None,
        }
    }

    /// The bytes of a Latin-1 builder that has room for `n` more, without growing and within its
    /// limit: where a writer of many short pieces (`native::cx_json`) appends at most `n` bytes
    /// itself. `None` when the builder is wide, failed, or would have to grow.
    #[inline(always)]
    pub(crate) fn latin1_room(&mut self, n: usize) -> Option<&mut Vec<u8>> {
        match &mut self.buf {
            Buf::Narrow(v) if v.capacity() - v.len() >= n && v.len() + n <= self.limit && !self.over => Some(v),
            _ => None,
        }
    }

    pub fn push_latin1(&mut self, b: &[u8]) {
        if !self.room(b.len()) {
            return;
        }
        match &mut self.buf {
            Buf::Narrow(v) => v.extend_from_slice(b),
            Buf::Wide(w) => w.extend(b.iter().map(|c| *c as u16)),
        }
    }

    pub fn push_units(&mut self, u: Units) {
        match u {
            Units::Narrow(b) => self.push_latin1(b),
            Units::Wide(src) => {
                if !self.room(src.len()) {
                    return;
                }
                if let Buf::Narrow(v) = &self.buf {
                    // The units widened, with room for these: a buffer the system cannot give
                    // fails the builder as a long one does.
                    let mut w: Vec<u16> = Vec::new();
                    if w.try_reserve(v.len() + src.len()).is_err() {
                        self.over = true;
                        return;
                    }
                    w.extend(v.iter().map(|c| *c as u16));
                    self.buf = Buf::Wide(w);
                }
                if let Buf::Wide(w) = &mut self.buf {
                    w.extend_from_slice(src);
                }
            }
        }
    }

    /// One UTF-16 code unit.
    pub fn push_unit(&mut self, u: u16) {
        if u > 0xff && matches!(self.buf, Buf::Narrow(_)) {
            return self.push_units(Units::Wide(&[u]));
        }
        if !self.room(1) {
            return;
        }
        match &mut self.buf {
            Buf::Narrow(v) => v.push(u as u8),
            Buf::Wide(w) => w.push(u),
        }
    }

    pub fn push_str(&mut self, s: &str) {
        if s.is_ascii() {
            self.push_latin1(s.as_bytes());
        } else {
            self.push_units(Units::Wide(&s.encode_utf16().collect::<Vec<_>>()));
        }
    }

    pub fn units(&self) -> Units<'_> {
        match &self.buf {
            Buf::Narrow(v) => Units::Narrow(v),
            Buf::Wide(w) => Units::Wide(w),
        }
    }

    pub fn len(&self) -> usize {
        self.units().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The number of units past which this builder fails.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// A push did not fit the limit: what the builder holds is cut short.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The string value (owned), or `TooLong` once a push passed the limit or when the system
    /// refuses the string's memory. Inside the VM only: a builtin gets the string as a handle
    /// (`Cx::string_from`).
    pub(crate) fn finish(&self) -> Result<Value, ConvError> {
        if self.over {
            return Err(ConvError::TooLong);
        }
        match &self.buf {
            Buf::Narrow(v) => try_from_latin1(v),
            Buf::Wide(w) => try_from_units(w),
        }
        .ok_or(ConvError::TooLong)
    }
}
