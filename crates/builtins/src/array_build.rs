//! `Array.prototype`'s methods that make a new array or move elements: `concat`, `flat`,
//! `flatMap`, `fill`, `copyWithin`, `reverse`, `splice`, `shift`, `unshift`, and the copying
//! forms `toReversed`, `toSpliced`, `with`.
//!
//! The spec moves elements one Set at a time, and where a source index is missing it deletes
//! the target (`delete_index`: not supported but on an array's last element). `splice` and
//! `unshift` that grow an array write past its end first; an array cannot have holes, so they
//! push placeholders before the moves. Nothing in between runs JS (an array's elements have no
//! accessors), so the result is the spec's.

use crate::array::{MAX_SAFE_INTEGER, Out, array_with_holes, check_array_length, plain_receiver, delete_index, present, set_length, too_long, with_capacity};
use crate::{callback, message_text, relative_index, this_object, to_object};
use tsundere_core::native::{Args, Cx, Handle, Throw, WellKnown};

/// `concat(...items)`: a new array (of the species, `Out`) of `this` and the items, one that is
/// concat-spreadable spread into its elements, anything else as one element; its `length` is
/// set at the end.
pub fn concat(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    // Nothing to ask (an ordinary result, IsConcatSpreadable is IsArray): the elements gathered,
    // the array made once.
    // A proxy among the items may stand for an array, which spreads: the spec's steps ask it.
    if plain_receiver(cx, this) && cx.spreadable_is_array() && args.iter().all(|e| e.proxy_target().is_none()) {
        let mut out = Vec::new();
        for e in core::iter::once(this).chain(args.iter()) {
            if e.is_array() {
                let len = cx.length_of_array_like(e)?;
                check_array_length(cx, out.len() as u64 + len)?;
                for k in 0..len {
                    out.push(present(cx, e, k)?);
                }
            } else {
                check_array_length(cx, out.len() as u64 + 1)?;
                out.push(Some(e.clone()));
            }
        }
        return array_with_holes(cx, out);
    }
    let t = this_object(cx, this, "Array.prototype.concat")?;
    let o = t.object();
    let mut out = Out::new(cx, o, 0)?;
    for e in core::iter::once(o).chain(args.iter()) {
        if spreadable(cx, e)? {
            let len = cx.length_of_array_like(e)?;
            if out.len() + len > MAX_SAFE_INTEGER {
                return Err(too_long(cx));
            }
            if matches!(out, Out::Plain(..)) {
                check_array_length(cx, out.len() + len)?;
            }
            for k in 0..len {
                let v = present(cx, e, k)?;
                out.push(cx, v)?;
            }
        } else {
            if out.len() >= MAX_SAFE_INTEGER {
                return Err(too_long(cx));
            }
            out.push(cx, Some(e.clone()))?;
        }
    }
    out.finish(cx, true)
}

/// IsConcatSpreadable(e) (ECMA-262 23.1.3.2.1): its `[Symbol.isConcatSpreadable]` when it has one
/// that is not undefined, else whether it is an array. Nothing is read while no program has
/// given any object that symbol (`Cx::spreadable_is_array`).
fn spreadable(cx: &mut Cx, e: &Handle) -> Result<bool, Throw> {
    if !e.is_object() {
        return Ok(false);
    }
    if !cx.spreadable_is_array() {
        let s = cx.get_key(e, &Handle::well_known(WellKnown::IsConcatSpreadable))?;
        if !s.is_undefined() {
            return Ok(s.to_boolean());
        }
    }
    cx.is_array(e)
}

/// FlattenIntoArray: the elements of `source` below `len` that are present, each through
/// `mapper(element, index, source)` when there is one, an array among them flattened into `out`
/// while `depth` lasts. Recursive, as the spec is: an array that contains itself under an
/// infinite depth ends in the stack-overflow RangeError, as in V8.
fn flatten(cx: &mut Cx, out: &mut Out, source: &Handle, len: u64, depth: f64, mapper: Option<(&Handle, &Handle)>) -> Result<(), Throw> {
    cx.check_stack()?;
    for k in 0..len {
        if !cx.has_index(source, k)? {
            continue;
        }
        let mut e = cx.get_index(source, k)?;
        if let Some((f, this_arg)) = mapper {
            e = cx.call(f, this_arg, &[e, Handle::integer(k as i64), source.clone()])?;
        }
        if depth > 0.0 && cx.is_array(&e)? {
            let n = cx.length_of_array_like(&e)?;
            // An infinite depth stays infinite.
            flatten(cx, out, &e, n, depth - 1.0, None)?;
        } else {
            check_array_length(cx, out.len() + 1)?;
            out.push(cx, Some(e))?;
        }
    }
    Ok(())
}

/// `flat(depth)`: a new array of the elements, those that are arrays flattened `depth` levels
/// deep (1 when undefined; a negative depth is 0).
pub fn flat(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    let depth = if args.get(0).is_undefined() { 1.0 } else { cx.to_integer_or_infinity(args.get(0))?.max(0.0) };
    let mut out = Out::new(cx, o, 0)?;
    flatten(cx, &mut out, o, len, depth, None)?;
    out.finish(cx, false)
}

/// `flatMap(mapperFunction, thisArg)`: `map`, then `flat(1)`.
pub fn flat_map(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    let f = callback(cx, args.get(0))?;
    let mut out = Out::new(cx, o, 0)?;
    flatten(cx, &mut out, o, len, 1.0, Some((f, args.get(1))))?;
    out.finish(cx, false)
}

/// `fill(value, start, end)`: sets every index from `start` to `end` (relative indices; `end`
/// undefined is the length) to `value`; returns `this`.
pub fn fill(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let from = relative_index(cx, args.get(1), len)?;
    let to = if args.get(2).is_undefined() { len } else { relative_index(cx, args.get(2), len)? };
    for k in from..to {
        cx.set_index(o, k, args.get(0))?;
    }
    Ok(o.clone())
}

/// One element moved, `o[to] = o[from]`, or `o[to]` deleted when `from` is missing.
fn move_element(cx: &mut Cx, o: &Handle, from: u64, to: u64) -> Result<(), Throw> {
    if cx.has_index(o, from)? {
        let v = cx.get_index(o, from)?;
        cx.set_index(o, to, &v)
    } else {
        delete_index(cx, o, to)
    }
}

/// `copyWithin(target, start, end)`: copies the elements from `start` to `end` over the ones
/// from `target` on, as if through a temporary (backward when the ranges overlap that way);
/// returns `this`.
pub fn copy_within(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let mut to = relative_index(cx, args.get(0), len)?;
    let mut from = relative_index(cx, args.get(1), len)?;
    let end = if args.get(2).is_undefined() { len } else { relative_index(cx, args.get(2), len)? };
    let count = end.saturating_sub(from).min(len - to);
    if from < to && to < from + count {
        for i in (0..count).rev() {
            move_element(cx, o, from + i, to + i)?;
        }
    } else {
        for _ in 0..count {
            move_element(cx, o, from, to)?;
            from += 1;
            to += 1;
        }
    }
    Ok(o.clone())
}

/// `reverse()`: swaps the elements end for end in place; returns `this`. A missing index swaps
/// as a deletion.
pub fn reverse(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    for lower in 0..len / 2 {
        let upper = len - lower - 1;
        let lower_value = if cx.has_index(o, lower)? { Some(cx.get_index(o, lower)?) } else { None };
        let upper_value = if cx.has_index(o, upper)? { Some(cx.get_index(o, upper)?) } else { None };
        match (lower_value, upper_value) {
            (Some(l), Some(u)) => {
                cx.set_index(o, lower, &u)?;
                cx.set_index(o, upper, &l)?;
            }
            (None, Some(u)) => {
                cx.set_index(o, lower, &u)?;
                delete_index(cx, o, upper)?;
            }
            (Some(l), None) => {
                delete_index(cx, o, lower)?;
                cx.set_index(o, upper, &l)?;
            }
            (None, None) => {}
        }
    }
    Ok(o.clone())
}

/// Grows an array by `n` placeholders before a method writes past its end (see the module
/// comment); another array-like takes the writes as properties.
fn make_room(cx: &mut Cx, o: &Handle, n: u64) -> Result<(), Throw> {
    if o.is_array() && n > 0 {
        let len = cx.length_of_array_like(o)?;
        check_array_length(cx, len + n)?;
        let fill = vec![Handle::undefined(); n as usize];
        cx.push(o, &fill)?;
    }
    Ok(())
}

/// The start and the count of the elements `splice` and `toSpliced` remove: no argument removes
/// nothing, a start alone removes the rest, a count is clamped to what there is.
fn splice_range(cx: &mut Cx, args: Args, len: u64) -> Result<(u64, u64), Throw> {
    let start = relative_index(cx, args.get(0), len)?;
    let skip = match args.len() {
        0 => 0,
        1 => len - start,
        _ => cx.to_integer_or_infinity(args.get(1))?.clamp(0.0, (len - start) as f64) as u64,
    };
    Ok((start, skip))
}

/// `splice(start, deleteCount, ...items)`: removes `deleteCount` elements from `start` and puts
/// the items there, moving the rest; returns the removed elements.
pub fn splice(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let (start, skip) = splice_range(cx, args, len)?;
    let items = args.as_slice().get(2..).unwrap_or(&[]);
    let count = items.len() as u64;
    if len - skip + count > MAX_SAFE_INTEGER {
        return Err(too_long(cx));
    }
    check_array_length(cx, skip)?;
    // The removed elements, of the species, whose `length` is set before `this` changes.
    let mut out = Out::new(cx, o, skip)?;
    for k in 0..skip {
        let v = present(cx, o, start + k)?;
        out.push(cx, v)?;
    }
    let removed = out.finish(cx, true)?;
    let new_len = len - skip + count;
    if count < skip {
        for k in start..len - skip {
            move_element(cx, o, k + skip, k + count)?;
        }
        for k in (new_len..len).rev() {
            delete_index(cx, o, k)?;
        }
    } else if count > skip {
        make_room(cx, o, count - skip)?;
        for k in (start..len - skip).rev() {
            move_element(cx, o, k + skip, k + count)?;
        }
    }
    for (i, item) in items.iter().enumerate() {
        cx.set_index(o, start + i as u64, item)?;
    }
    set_length(cx, o, new_len)?;
    Ok(removed)
}

/// `shift()`: removes the first element and returns it, moving the others down; undefined on an
/// empty array-like (whose length is still set, to 0).
pub fn shift(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    if len == 0 {
        set_length(cx, o, 0)?;
        return Ok(Handle::undefined());
    }
    let first = cx.get_index(o, 0)?;
    for k in 1..len {
        move_element(cx, o, k, k - 1)?;
    }
    delete_index(cx, o, len - 1)?;
    set_length(cx, o, len - 1)?;
    Ok(first)
}

/// `unshift(...items)`: puts the items in front, moving the elements up; returns the new length.
pub fn unshift(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let t = this_object(cx, this, "")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let count = args.len() as u64;
    if count > 0 {
        if len + count > MAX_SAFE_INTEGER {
            return Err(too_long(cx));
        }
        make_room(cx, o, count)?;
        for k in (0..len).rev() {
            move_element(cx, o, k, k + count)?;
        }
        for (j, item) in args.iter().enumerate() {
            cx.set_index(o, j as u64, item)?;
        }
    }
    set_length(cx, o, len + count)?;
    Ok(Handle::integer((len + count) as i64))
}

/// `toReversed()`: a new array of the elements in reverse order (a missing one as undefined).
pub fn to_reversed(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    check_array_length(cx, len)?;
    let mut out = with_capacity(len);
    for k in (0..len).rev() {
        out.push(cx.get_index(o, k)?);
    }
    Ok(cx.array(out))
}

/// `toSpliced(start, skipCount, ...items)`: `splice` on a copy, which it returns (a missing
/// element reads as undefined).
pub fn to_spliced(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    let (start, skip) = splice_range(cx, args, len)?;
    let items = args.as_slice().get(2..).unwrap_or(&[]);
    let new_len = len - skip + items.len() as u64;
    if new_len > MAX_SAFE_INTEGER {
        return Err(too_long(cx));
    }
    check_array_length(cx, new_len)?;
    let mut out = with_capacity(new_len);
    for k in 0..start {
        out.push(cx.get_index(o, k)?);
    }
    out.extend(items.iter().cloned());
    for k in start + skip..len {
        out.push(cx.get_index(o, k)?);
    }
    Ok(cx.array(out))
}

/// `with(index, value)`: a copy with the element at `index` (from the end when negative)
/// replaced; a RangeError when there is no such index.
pub fn with(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    let rel = cx.to_integer_or_infinity(args.get(0))?;
    let index = if rel >= 0.0 { rel } else { len as f64 + rel };
    if index < 0.0 || index >= len as f64 {
        let text = message_text(cx, args.get(0))?;
        return Err(cx.range_error(&format!("Invalid index : {text}")));
    }
    check_array_length(cx, len)?;
    let index = index as u64;
    let mut out = with_capacity(len);
    for k in 0..len {
        out.push(if k == index { args.get(1).clone() } else { cx.get_index(o, k)? });
    }
    Ok(cx.array(out))
}
