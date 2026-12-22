//! `Cx`: `JSON.stringify`'s walk of plain values, and the state it shares with the builtin's
//! generic steps (`JsonWalk`).
//!
//! The builtin (`builtins/json.rs`) has SerializeJSONProperty's steps: `toJSON`, the replacer, a
//! wrapper unboxed, an object written member by member, the cycle's message. Every value it has
//! prepared it hands here (`Cx::json_write`): a primitive is written, and a plain object or array
//! is walked here, its members read where they are, with no call, no count taken and no list of
//! keys made. Whatever else the walk meets it hands back (`JsonSteps`), for that value alone, and
//! goes on after it. The split is at the value: the walk needs the slots and the elements as they
//! are, which the contract lends no builtin (it is mutable heap storage the program's code can
//! move), and a builtin that asked for each member as a handle would pay a count and a call per
//! value, which is the cost this walk is here to remove. What crosses the boundary is handles: the
//! value to prepare or to write, the object it was read from, the stack of objects.
//!
//! A plain object is an ordinary object with no native data (no wrapper, no `Date`, no `Map`)
//! whose enumerable keys are data properties, with no `toJSON` on it or up its chain; a plain
//! array is an array without holes (ordinary, closed or dense) with no `toJSON` on it or up its
//! chain. A value of either serializes as SerializeJSONProperty would have it with nothing to do:
//! no `toJSON` to call, no replacer (the walk is off when there is one: `JsonWalk::new`), no
//! wrapper, nothing callable; and Get of each member is the value in its slot or element, an own
//! data property's. What is known of a shape is kept for the call (`Layout`): whether it is plain,
//! its enumerable keys in JS's order (`own::ordered_keys`, what `Cx::own_keys` lists), each with
//! its slot and its text quoted, `"key":`.
//!
//! Nothing runs while the walk reads; what the builtin's steps run (a getter, `toJSON`, a proxy's
//! trap) can change anything. So:
//!
//! - A layout is proved under the prototype epoch (shape.rs, "The prototype epoch"): between two
//!   moves of it no object on any prototype chain changed its keys, so a `toJSON` found nowhere is
//!   still nowhere, and no shape was freed (a freed shape's address can be another's). The table is
//!   emptied when the epoch has moved, and the walk is off once it has stopped. A dictionary shape
//!   changes in place: its layout is made for the one visit.
//! - The objects being walked are on the stack raw (`Frame`), with no count. Before the builtin is
//!   asked anything they move to its part of the stack (`stack`), counted, in order: its cycle
//!   check and message see the whole path, and nothing the walk is inside can be freed under it.
//! - Once the builtin has been asked something, the next member of the object or array being
//!   walked is proved again before it is read where it is: the object's shape the layout's (in the
//!   same state, for a dictionary) under the same epoch, the element there and no hole; else it is
//!   the builtin that reads it (Get), as the generic steps do.
//!
//! The text is the builtin's `StrBuf`, written in place while it is Latin-1 and has room
//! (`StrBuf::latin1_room`: a piece is a copy, not a call), and its bytes are kept from one call to
//! the next (`SPARE`).

use super::{Cx, Handle, StrBuf, Throw, Units};
use crate::object::{Array, HOST, Header, KIND_ARRAY, KIND_OBJECT, Obj, incref, incref_if_heap, is_holeless_array, lookup};
use crate::rt::{self, Shape};
use crate::value::Value;
use crate::vm::Ty;
use std::rc::Rc;

/// How an object on the stack was reached, for the message of a cycle: it is the value being
/// serialized, or the element at an index, or the property of a name.
pub enum JsonVia {
    Root,
    Index(u64),
    Name(Handle),
}

/// The key a member is serialized under: an element's index, or a property's name (a string).
#[derive(Clone, Copy)]
pub enum JsonKey<'k> {
    Index(u64),
    Name(&'k Handle),
}

/// What the walk asks of `JSON.stringify`'s generic steps, for a value it does not write itself.
pub trait JsonSteps {
    /// SerializeJSONProperty up to the writing: the value of `key` of `holder` (`value`, read
    /// already; else read here, Get), after `toJSON`, the replacer and a wrapper unboxed. `None`
    /// when it serializes to nothing (undefined, a function, a symbol).
    fn prepare(&mut self, cx: &mut Cx, holder: &Handle, key: JsonKey, value: Option<Handle>) -> Result<Option<Handle>, Throw>;

    /// Writes a value `prepare` kept that the walk does not: an object that is not plain (put on
    /// the stack, its members, taken off), a BigInt (its TypeError).
    fn write(&mut self, cx: &mut Cx, walk: &mut JsonWalk, value: &Handle, via: JsonVia) -> Result<(), Throw>;
}

/// How many shapes the walk keeps the layout of: a table by address, a new layout taking the
/// place of the one there.
const TABLE: usize = 64;

/// The state of one `JSON.stringify`: the text so far, the objects being written, the gap, and
/// what the walk knows of the shapes it met.
pub struct JsonWalk {
    /// The text written so far.
    pub out: StrBuf,
    /// The objects being written, outermost first, counted, with how each was reached: the
    /// builtin's, and those the walk was inside when it asked the builtin something.
    stack: Vec<(JsonVia, Handle)>,
    /// The objects the walk is inside since it last asked, above `stack`, borrowed.
    frames: Vec<Frame>,
    gap: StrBuf,
    /// The gap repeated, as long as the deepest indentation written so far.
    indent: StrBuf,
    /// Plain values are walked here (there is no replacer).
    plain: bool,
    to_json: u32,
    /// The prototype epoch `table` was filled under.
    epoch: u32,
    /// How many times the builtin was asked something: what tells a walk that code may have run.
    asked: u64,
    table: Vec<Option<Rc<Layout>>>,
}

/// The bytes of the last call's text, kept for the next: a text of a few hundred kilobytes is
/// written again without growing its buffer from nothing (a copy at each doubling, and memory the
/// system maps afresh). At most `SPARE_MAX` bytes are kept: 2 MB holds what an API answers with
/// and is little for a host to hold idle (a phone's); the buffer of a longer text is given back.
static mut SPARE: Vec<u8> = Vec::new();

const SPARE_MAX: usize = 1 << 21;

impl Drop for JsonWalk {
    fn drop(&mut self) {
        if let Some(v) = self.out.take_bytes()
            && v.capacity() <= SPARE_MAX
        {
            unsafe { *(&raw mut SPARE) = v };
        }
    }
}

/// Gives back the kept bytes (`SPARE`): the VM is dropped.
pub(crate) fn release_spare() {
    unsafe { *(&raw mut SPARE) = Vec::new() };
}

/// An object the walk is inside: borrowed, and how it was reached.
struct Frame {
    o: Value,
    via: FrameVia,
}

enum FrameVia {
    Given(JsonVia),
    Index(u32),
    /// The property of an atom.
    Name(u32),
}

impl FrameVia {
    fn into_via(self) -> JsonVia {
        match self {
            FrameVia::Given(via) => via,
            FrameVia::Index(k) => JsonVia::Index(k as u64),
            FrameVia::Name(atom) => JsonVia::Name(Handle::from_raw(rt::atom_string(atom))),
        }
    }
}

/// What the walk knows of a shape (a tree shape's for the call, a dictionary shape's for one visit).
struct Layout {
    shape: *const Shape,
    /// A dictionary shape's state when the layout was made (0 for a tree shape).
    stamp: u64,
    /// `toJSON` is a property of an object of the shape, its own or up its chain.
    to_json: bool,
    /// Some enumerable key is an accessor's (not listed: the object is not plain).
    accessor: bool,
    /// The enumerable keys in JS's order.
    members: Vec<Member>,
    /// Each member's name, a string.
    names: Vec<Handle>,
    /// Each member's name quoted, then `:`, back to back.
    text: StrBuf,
}

struct Member {
    slot: usize,
    atom: u32,
    /// Where the member's `"name":` is in `text`.
    from: usize,
    to: usize,
}

impl Layout {
    /// The layout of `shape`, whose `toJSON` is the atom `to_json`.
    ///
    /// # Safety
    ///
    /// `shape` is a live shape whose prototypes are alive.
    unsafe fn of(shape: *const Shape, to_json: u32) -> Layout {
        unsafe {
            // Where Get of `toJSON` finds it (`interp::get_named` on an ordinary object or an array).
            let to_json = (*shape).find(to_json).is_some() || lookup((*shape).proto, to_json).is_some();
            let mut l = Layout { shape, stamp: (*shape).stamp, to_json, accessor: false, members: Vec::new(), names: Vec::new(), text: StrBuf::default() };
            if to_json {
                return l;
            }
            for (atom, enumerable) in crate::own::ordered_keys(shape) {
                if !enumerable {
                    continue;
                }
                let Some(slot) = (*shape).find(atom) else { continue };
                if (*shape).is_accessor(slot) {
                    l.accessor = true;
                    break;
                }
                let name = Handle::from_raw(rt::atom_string(atom));
                let from = l.text.len();
                quote_json(&mut l.text, name.as_units().expect("a key is a string"));
                l.text.push_latin1(b":");
                l.members.push(Member { slot, atom, from, to: l.text.len() });
                l.names.push(name);
            }
            l
        }
    }
}

/// The prototype epoch now.
#[inline(always)]
fn epoch() -> u32 {
    unsafe { (*rt::rt()).proto_epoch }
}

/// A borrowed value as a handle of its own.
#[inline(always)]
unsafe fn owned(x: Value) -> Handle {
    unsafe { incref_if_heap(x) };
    Handle::from_raw(x)
}

/// The first `n` units of `u`.
fn head(u: Units<'_>, n: usize) -> Units<'_> {
    match u {
        Units::Narrow(b) => Units::Narrow(&b[..n]),
        Units::Wide(w) => Units::Wide(&w[..n]),
    }
}

impl JsonWalk {
    /// The state of a call with this gap (empty: none); the plain walk is on when `plain` (no
    /// replacer, neither a function nor a list of names).
    pub fn new(gap: StrBuf, plain: bool) -> JsonWalk {
        JsonWalk {
            out: StrBuf::over_bytes(unsafe { core::ptr::replace(&raw mut SPARE, Vec::new()) }),
            stack: Vec::new(),
            frames: Vec::new(),
            gap,
            indent: StrBuf::default(),
            plain,
            to_json: rt::intern("toJSON"),
            epoch: epoch(),
            asked: 0,
            table: (0..TABLE).map(|_| None).collect(),
        }
    }

    /// Whether there is a gap: members go on lines of their own.
    pub fn has_gap(&self) -> bool {
        !self.gap.is_empty()
    }

    /// How many objects are being written: the indentation of the members of the innermost.
    pub fn depth(&self) -> usize {
        self.stack.len() + self.frames.len()
    }

    /// A line break and the indentation of `depth` levels (the gap `depth` times).
    pub fn newline(&mut self, depth: usize) {
        put(&mut self.out, b"\n");
        let n = self.gap.len() * depth;
        while self.indent.len() < n {
            self.indent.push_units(self.gap.units());
        }
        put_units(&mut self.out, head(self.indent.units(), n));
    }

    /// The objects being written, outermost first, with how each was reached. Complete whenever
    /// the builtin's steps run.
    pub fn stack(&self) -> &[(JsonVia, Handle)] {
        &self.stack
    }

    /// Puts `o` on the stack, reached by `via` (the builtin has checked that it is not there).
    pub fn enter(&mut self, via: JsonVia, o: Handle) {
        self.stack.push((via, o));
    }

    /// Takes the innermost object off the stack.
    pub fn leave(&mut self) {
        if self.frames.pop().is_none() {
            self.stack.pop();
        }
    }

    /// Moves the objects the walk is inside to `stack`, counted: what comes before asking the
    /// builtin anything.
    fn settle(&mut self) {
        let (frames, stack) = (&mut self.frames, &mut self.stack);
        for f in frames.drain(..) {
            unsafe { incref(f.o) };
            stack.push((f.via.into_via(), Handle::from_raw(f.o)));
        }
        self.asked += 1;
    }

    /// Whether `x` is on the stack.
    fn on_stack(&self, x: Value) -> bool {
        self.frames.iter().any(|f| f.o == x) || self.stack.iter().any(|(_, h)| h.raw() == x)
    }

    /// The layout of `shape`, kept under the epoch now; `None` once the epoch has stopped.
    ///
    /// # Safety
    ///
    /// `shape` is the shape of a live object.
    unsafe fn layout(&mut self, shape: *const Shape) -> Option<Rc<Layout>> {
        unsafe {
            let e = epoch();
            if e != self.epoch {
                self.table.iter_mut().for_each(|l| *l = None);
                self.epoch = e;
            }
            if e == u32::MAX {
                return None;
            }
            if (*shape).dict {
                return Some(Rc::new(Layout::of(shape, self.to_json)));
            }
            let at = ((shape as usize as u64 >> 4).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58) as usize % TABLE;
            if let Some(l) = &self.table[at]
                && l.shape == shape
            {
                return Some(l.clone());
            }
            let l = Rc::new(Layout::of(shape, self.to_json));
            self.table[at] = Some(l.clone());
            Some(l)
        }
    }

    /// The layout of `x` when it is a plain object or array (see the module comment).
    ///
    /// # Safety
    ///
    /// `x` is a live value.
    #[inline]
    unsafe fn plain(&mut self, x: Value) -> Option<Rc<Layout>> {
        unsafe {
            if !self.plain || !x.is_object() {
                return None;
            }
            let h = x.ptr::<Header>();
            let array = match (*h).kind {
                KIND_OBJECT if (*h).b & HOST == 0 => false,
                KIND_ARRAY if is_holeless_array(h) => true,
                _ => return None,
            };
            let l = self.layout((*(h as *mut Obj)).shape)?;
            (!l.to_json && (array || !l.accessor)).then_some(l)
        }
    }

    /// Writes `x` when it is a primitive the walk writes as it is: null, a boolean, a number (null
    /// when not finite; -0 as `0`, as ToString has it), a string quoted. Whether it was one.
    ///
    /// # Safety
    ///
    /// `x` is a live value.
    #[inline(always)]
    unsafe fn scalar(&mut self, x: Value) -> bool {
        unsafe {
            if x.is_int() {
                push_int(&mut self.out, x.as_int());
            } else if x.is_double() {
                push_double(&mut self.out, x.as_double());
            } else if x.is_string() {
                quote_json(&mut self.out, crate::string::units(x.ptr()));
            } else if x == Value::NULL {
                put(&mut self.out, b"null");
            } else if x == Value::TRUE {
                put(&mut self.out, b"true");
            } else if x == Value::FALSE {
                put(&mut self.out, b"false");
            } else {
                return false;
            }
            true
        }
    }

    /// What comes before member `i` of an object of `l`: a comma after another, the line and the
    /// indentation with a gap, the name.
    #[inline(always)]
    fn member(&mut self, any: bool, gap: bool, depth: usize, l: &Layout, i: usize) {
        if any {
            put(&mut self.out, b",");
        }
        if gap {
            self.newline(depth);
        }
        let m = &l.members[i];
        put_units(&mut self.out, match l.text.units() {
            Units::Narrow(b) => Units::Narrow(&b[m.from..m.to]),
            Units::Wide(w) => Units::Wide(&w[m.from..m.to]),
        });
        if gap {
            put(&mut self.out, b" ");
        }
    }
}

/// Appends `b` to `out`: in place, with no call, when the builder is Latin-1 and has room for it
/// (`StrBuf::latin1_room`); a piece of 16 bytes or fewer is copied as two words that may overlap.
#[inline(always)]
fn put(out: &mut StrBuf, b: &[u8]) {
    let n = b.len();
    let Some(v) = out.latin1_room(n) else { return out.push_latin1(b) };
    unsafe {
        let (src, dst) = (b.as_ptr(), v.as_mut_ptr().add(v.len()));
        if n > 16 {
            core::ptr::copy_nonoverlapping(src, dst, n);
        } else if n >= 8 {
            (dst as *mut u64).write_unaligned((src as *const u64).read_unaligned());
            (dst.add(n - 8) as *mut u64).write_unaligned((src.add(n - 8) as *const u64).read_unaligned());
        } else if n >= 4 {
            (dst as *mut u32).write_unaligned((src as *const u32).read_unaligned());
            (dst.add(n - 4) as *mut u32).write_unaligned((src.add(n - 4) as *const u32).read_unaligned());
        } else if n > 0 {
            *dst = *src;
            *dst.add(n / 2) = *src.add(n / 2);
            *dst.add(n - 1) = *src.add(n - 1);
        }
        v.set_len(v.len() + n);
    }
}

/// `put` of units of either width.
#[inline(always)]
fn put_units(out: &mut StrBuf, u: Units) {
    match u {
        Units::Narrow(b) => put(out, b),
        Units::Wide(_) => out.push_units(u),
    }
}

/// Whether the walk writes `x` as it is (`JsonWalk::scalar`).
#[inline(always)]
fn is_scalar(x: Value) -> bool {
    x.is_int() || x.is_double() || x.is_string() || x == Value::NULL || x == Value::TRUE || x == Value::FALSE
}

/// The decimal text of an int32 (ToString's).
#[inline]
fn push_int(out: &mut StrBuf, i: i32) {
    let mut digits = [0u8; 11];
    let mut at = digits.len();
    let mut n = i.unsigned_abs();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if i < 0 {
        at -= 1;
        digits[at] = b'-';
    }
    put(out, &digits[at..]);
}

/// A double as JSON has it: ToString's text when it is finite, `null` otherwise.
#[inline]
fn push_double(out: &mut StrBuf, d: f64) {
    if d.is_finite() {
        put(out, ryu_js::Buffer::new().format(d).as_bytes());
    } else {
        put(out, b"null");
    }
}

impl Cx {
    /// Writes a value `JSON.stringify`'s steps kept (`JsonSteps::prepare`), reached by `via`: a
    /// primitive as JSON has it, a plain object or array walked here, anything else by
    /// `steps.write`.
    pub fn json_write(&mut self, walk: &mut JsonWalk, v: &Handle, via: JsonVia, steps: &mut dyn JsonSteps) -> Result<(), Throw> {
        self.json_value(walk, v, FrameVia::Given(via), steps)
    }

    fn json_value(&mut self, walk: &mut JsonWalk, v: &Handle, via: FrameVia, steps: &mut dyn JsonSteps) -> Result<(), Throw> {
        let x = v.raw();
        unsafe {
            if walk.scalar(x) {
                return Ok(());
            }
            // `v` holds the object for as long as it is walked.
            if let Some(l) = walk.plain(x) {
                return self.json_container(walk, x, via, &l, steps);
            }
        }
        walk.settle();
        steps.write(self, walk, v, via.into_via())
    }

    /// Writes the plain object or array `x` (borrowed, alive while it is walked: see the module
    /// comment), of layout `l`, reached by `via`. On the stack it is the builtin's to write: the
    /// cycle's TypeError.
    unsafe fn json_container(&mut self, walk: &mut JsonWalk, x: Value, via: FrameVia, l: &Layout, steps: &mut dyn JsonSteps) -> Result<(), Throw> {
        unsafe {
            let array = (*x.ptr::<Header>()).kind == KIND_ARRAY;
            // One with no members is written as it is, with nothing to nest.
            let empty = if array { (*x.ptr::<Array>()).len == 0 } else { l.members.is_empty() };
            if !empty {
                self.check_stack()?;
            }
            if walk.on_stack(x) {
                let v = owned(x);
                walk.settle();
                return steps.write(self, walk, &v, via.into_via());
            }
            if empty {
                put(&mut walk.out, if array { b"[]" } else { b"{}" });
                return Ok(());
            }
            walk.frames.push(Frame { o: x, via });
            if array {
                self.json_array(walk, x, steps)?;
            } else {
                self.json_object(walk, x, l, steps)?;
            }
            walk.leave();
            Ok(())
        }
    }

    /// `holder`'s member `key` prepared by the builtin (`value` read already, or read there).
    fn json_ask(&mut self, walk: &mut JsonWalk, holder: Value, key: JsonKey, value: Option<Handle>, steps: &mut dyn JsonSteps) -> Result<Option<Handle>, Throw> {
        // `holder` is on the stack, counted, once the walk has settled.
        walk.settle();
        let holder = unsafe { owned(holder) };
        steps.prepare(self, &holder, key, value)
    }

    unsafe fn json_object(&mut self, walk: &mut JsonWalk, x: Value, l: &Layout, steps: &mut dyn JsonSteps) -> Result<(), Throw> {
        unsafe {
            let o = x.ptr::<Obj>();
            let (gap, depth, since) = (walk.has_gap(), walk.depth(), epoch());
            let mut asked = walk.asked;
            // The members are read from their slots: nothing ran since the layout was proved, or
            // it is proved again.
            let mut read = true;
            let mut any = false;
            put(&mut walk.out, b"{");
            for (i, m) in l.members.iter().enumerate() {
                if walk.asked != asked {
                    asked = walk.asked;
                    read = read && epoch() == since && (*o).shape == l.shape && (*(*o).shape).stamp == l.stamp;
                }
                let value = if read {
                    let v = *crate::property::slot_ptr(o, m.slot);
                    if is_scalar(v) {
                        walk.member(any, gap, depth, l, i);
                        walk.scalar(v);
                        any = true;
                        continue;
                    }
                    if v == Value::UNDEFINED || v.is_symbol() {
                        continue;
                    }
                    if let Some(inner) = walk.plain(v) {
                        walk.member(any, gap, depth, l, i);
                        self.json_container(walk, v, FrameVia::Name(m.atom), &inner, steps)?;
                        any = true;
                        continue;
                    }
                    Some(owned(v))
                } else {
                    None
                };
                if let Some(p) = self.json_ask(walk, x, JsonKey::Name(&l.names[i]), value, steps)? {
                    walk.member(any, gap, depth, l, i);
                    self.json_value(walk, &p, FrameVia::Name(m.atom), steps)?;
                    any = true;
                }
            }
            if gap && any {
                walk.newline(depth - 1);
            }
            put(&mut walk.out, b"}");
            Ok(())
        }
    }

    unsafe fn json_array(&mut self, walk: &mut JsonWalk, x: Value, steps: &mut dyn JsonSteps) -> Result<(), Throw> {
        unsafe {
            let a = x.ptr::<Array>();
            let len = (*a).len;
            let (gap, depth) = (walk.has_gap(), walk.depth());
            put(&mut walk.out, b"[");
            if let Some(kind) = crate::dense::kind(a) {
                // Numbers of one kind, and no code runs.
                for k in 0..len as usize {
                    if k > 0 {
                        put(&mut walk.out, b",");
                    }
                    if gap {
                        walk.newline(depth);
                    }
                    let v = *(*a).elems.add(k);
                    match kind {
                        Ty::I32 => push_int(&mut walk.out, v.as_int()),
                        _ => push_double(&mut walk.out, v.as_double()),
                    }
                }
            } else {
                let asked = walk.asked;
                for k in 0..len {
                    if k > 0 {
                        put(&mut walk.out, b",");
                    }
                    if gap {
                        walk.newline(depth);
                    }
                    // Once code may have run, an element is read where it is when it is there.
                    let there = walk.asked == asked || (k < (*a).len && *(*a).elems.add(k as usize) != Value::HOLE);
                    let value = if there {
                        let v = *(*a).elems.add(k as usize);
                        if walk.scalar(v) {
                            continue;
                        }
                        if v == Value::UNDEFINED || v.is_symbol() {
                            put(&mut walk.out, b"null");
                            continue;
                        }
                        if let Some(inner) = walk.plain(v) {
                            self.json_container(walk, v, FrameVia::Index(k), &inner, steps)?;
                            continue;
                        }
                        Some(owned(v))
                    } else {
                        None
                    };
                    match self.json_ask(walk, x, JsonKey::Index(k as u64), value, steps)? {
                        Some(p) => self.json_value(walk, &p, FrameVia::Index(k), steps)?,
                        None => put(&mut walk.out, b"null"),
                    }
                }
            }
            if gap && len > 0 {
                walk.newline(depth - 1);
            }
            put(&mut walk.out, b"]");
            Ok(())
        }
    }
}

/// QuoteJSONString: `"`, the units with `"`, `\` and the control characters escaped (the short
/// forms where JSON has them, `\u00XX` otherwise) and a lone surrogate as `\uDXXX`, `"`. The
/// units between two escapes are found in one scan, eight bytes at a time in a Latin-1 string,
/// and appended in one copy.
pub fn quote_json(out: &mut StrBuf, u: Units) {
    put(out, b"\"");
    match u {
        Units::Narrow(b) => {
            let (mut run, mut i) = (0, 0);
            while i < b.len() {
                if let Some(w) = b.get(i..i + 8) {
                    if !needs_escape(u64::from_le_bytes(w.try_into().unwrap())) {
                        i += 8;
                        continue;
                    }
                }
                let c = b[i];
                if ESCAPED[c as usize] {
                    put(out, &b[run..i]);
                    escape(out, c as u16);
                    run = i + 1;
                }
                i += 1;
            }
            put(out, &b[run..]);
        }
        Units::Wide(w) => {
            let (mut run, mut i) = (0, 0);
            while i < w.len() {
                let c = w[i];
                if c < 0x100 && ESCAPED[c as usize] {
                    out.push_units(Units::Wide(&w[run..i]));
                    escape(out, c);
                    run = i + 1;
                } else if (0xd800..0xe000).contains(&c) {
                    if c < 0xdc00 && i + 1 < w.len() && (0xdc00..0xe000).contains(&w[i + 1]) {
                        // A pair stays as it is.
                        i += 1;
                    } else {
                        out.push_units(Units::Wide(&w[run..i]));
                        hex_escape(out, c);
                        run = i + 1;
                    }
                }
                i += 1;
            }
            out.push_units(Units::Wide(&w[run..]));
        }
    }
    put(out, b"\"");
}

/// Whether one of the eight bytes of `w` may be one `ESCAPED` marks: below 0x20, `"` or `\`. Never
/// false for such a word (a byte past the first such one may be taken for one too).
#[inline(always)]
fn needs_escape(w: u64) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let below = w.wrapping_sub(ONES * 0x20) & !w;
    let quote = (w ^ ONES * 0x22).wrapping_sub(ONES) & !(w ^ ONES * 0x22);
    let backslash = (w ^ ONES * 0x5c).wrapping_sub(ONES) & !(w ^ ONES * 0x5c);
    (below | quote | backslash) & HIGH != 0
}

/// The units below 0x100 that QuoteJSONString escapes: `"`, `\` and the control characters.
const ESCAPED: [bool; 256] = {
    let mut t = [false; 256];
    let mut i = 0;
    while i < 0x20 {
        t[i] = true;
        i += 1;
    }
    t[0x22] = true;
    t[0x5c] = true;
    t
};

/// The escape of a unit `ESCAPED` marks.
fn escape(out: &mut StrBuf, c: u16) {
    match c {
        0x22 => put(out, b"\\\""),
        0x5c => put(out, b"\\\\"),
        0x08 => put(out, b"\\b"),
        0x0c => put(out, b"\\f"),
        0x0a => put(out, b"\\n"),
        0x0d => put(out, b"\\r"),
        0x09 => put(out, b"\\t"),
        _ => hex_escape(out, c),
    }
}

/// `\uXXXX`, lowercase.
fn hex_escape(out: &mut StrBuf, c: u16) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let d = |shift: u16| HEX[(c >> shift & 0xf) as usize];
    put(out, &[b'\\', b'u', d(12), d(8), d(4), d(0)]);
}
