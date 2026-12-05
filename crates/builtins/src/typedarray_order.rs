//! The typed arrays' methods that make a typed array from another (`map`, `filter`, `toSorted`,
//! `toReversed`, `with`) or move its elements (`sort`, `copyWithin`). The new array is of the
//! receiver's type (`map` and `filter` ask its species). The elements are numbers or BigInts, so
//! reading one runs no JS; the callbacks, the conversions of the arguments and of what a callback
//! returns do.

use crate::array_sort::{comparator, sort_by_comparator};
use crate::message_text;
use crate::typedarray::{fresh, of_values, relative, species_create, this_typed, this_typed_for, to_element};
use tsundere_core::native::{Args, Cx, Handle, Throw};

/// A callback argument: a TypeError unless it is callable (V8's message for the typed arrays'
/// methods: "1 is not a function").
fn callback<'a>(cx: &mut Cx, f: &'a Handle) -> Result<&'a Handle, Throw> {
    if f.is_callable() {
        return Ok(f);
    }
    let text = message_text(cx, f)?;
    Err(cx.type_error(&format!("{text} is not a function")))
}

/// The elements of a typed array of `len` elements, in order, read at once.
fn elements(cx: &mut Cx, t: &Handle, len: usize) -> Result<Vec<Handle>, Throw> {
    match cx.typed_elements(t) {
        Some(values) => Ok(values),
        None => (0..len as u64).map(|k| cx.get_index(t, k)).collect(),
    }
}

/// `map(callbackfn, thisArg)`: a typed array of the same type and length holding
/// `callbackfn(element, index, this)` for each element.
pub fn map(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (elem, len) = this_typed(cx, this)?;
    let f = callback(cx, args.get(0))?;
    let out = species_create(cx, this, elem, len)?;
    for k in 0..len as u64 {
        let v = cx.get_index(this, k)?;
        let r = cx.call(f, args.get(1), &[v, Handle::integer(k as i64), this.clone()])?;
        cx.set_index(&out, k, &r)?;
    }
    Ok(out)
}

/// `filter(callbackfn, thisArg)`: a typed array of the same type holding the elements for which
/// `callbackfn(element, index, this)` is truthy.
pub fn filter(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (elem, len) = this_typed(cx, this)?;
    let f = callback(cx, args.get(0))?;
    let mut kept = Vec::new();
    for k in 0..len as u64 {
        let v = cx.get_index(this, k)?;
        if cx.call(f, args.get(1), &[v.clone(), Handle::integer(k as i64), this.clone()])?.to_boolean() {
            kept.push(v);
        }
    }
    let out = species_create(cx, this, elem, kept.len())?;
    for (i, v) in kept.iter().enumerate() {
        cx.set_index(&out, i as u64, v)?;
    }
    Ok(out)
}

/// Writes `values` (of the array's content type: read from a typed array of its type) to the
/// typed array `t` from element 0, at once when it can.
fn write_back(cx: &mut Cx, t: &Handle, values: &[Handle]) -> Result<(), Throw> {
    if cx.store_numbers(t, 0, values) {
        return Ok(());
    }
    for (k, v) in values.iter().enumerate() {
        cx.set_index(t, k as u64, v)?;
    }
    Ok(())
}

/// `sort(comparefn)`: the elements sorted in place, in TypedArray's SortCompare order; `this`.
/// Without a comparator the order is numeric (`Cx::sort_typed`: a sort of the elements' bits,
/// with no value made); with one, the values are read first, sorted by its calls (stable), and
/// written back, whatever it did to the array meanwhile.
pub fn sort(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cmp = comparator(cx, args.get(0))?;
    let (_, len) = this_typed_for(cx, this, "sort")?;
    match cmp {
        None => {
            cx.sort_typed(this);
        }
        Some(f) => {
            let values = elements(cx, this, len)?;
            let values = sort_by_comparator(cx, values, f)?;
            write_back(cx, this, &values)?;
        }
    }
    Ok(this.clone())
}

/// `toSorted(comparefn)`: a sorted copy, a new array of the same type made first.
pub fn to_sorted(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cmp = comparator(cx, args.get(0))?;
    let (elem, len) = this_typed_for(cx, this, "toSorted")?;
    let out = fresh(cx, elem, len)?;
    match cmp {
        None => {
            // The bytes copied, then sorted where they are (a NaN of any bits becomes the
            // canonical one, as reading and writing it gives).
            cx.copy_typed_bytes(this, 0, &out, 0, len * elem.size());
            cx.sort_typed(&out);
        }
        Some(f) => {
            let values = elements(cx, this, len)?;
            let values = sort_by_comparator(cx, values, f)?;
            write_back(cx, &out, &values)?;
        }
    }
    Ok(out)
}

/// `toReversed()`: a copy in the reverse order.
pub fn to_reversed(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    let (elem, len) = this_typed_for(cx, this, "toReversed")?;
    let mut values = elements(cx, this, len)?;
    values.reverse();
    of_values(cx, elem, &values)
}

/// `with(index, value)`: a copy with the element at `index` (from the end when negative) set to
/// ToNumber(value) (ToBigInt for the BigInts' types), which is converted before the index is
/// checked.
pub fn with(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (elem, len) = this_typed(cx, this)?;
    let rel = cx.to_integer_or_infinity(args.get(0))?;
    let at = if rel < 0.0 { len as f64 + rel } else { rel };
    let v = to_element(cx, elem, args.get(1))?;
    if !(0.0..len as f64).contains(&at) {
        return Err(cx.range_error("Invalid typed array index"));
    }
    let mut values = elements(cx, this, len)?;
    values[at as usize] = v;
    of_values(cx, elem, &values)
}

/// `copyWithin(target, start, end)`: the elements `start..end` copied to `target` (each a
/// relative index), as many as fit; `this`.
pub fn copy_within(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let (_, len) = this_typed(cx, this)?;
    let to = relative(cx, args.get(0), len, 0)?;
    let from = relative(cx, args.get(1), len, 0)?;
    let end = relative(cx, args.get(2), len, len)?;
    let count = end.saturating_sub(from).min(len - to);
    // Read first: the ranges may overlap.
    let mut values = Vec::with_capacity(count);
    for k in from..from + count {
        values.push(cx.get_index(this, k as u64)?);
    }
    for (i, v) in values.iter().enumerate() {
        cx.set_index(this, (to + i) as u64, v)?;
    }
    Ok(this.clone())
}
