//! The typed arrays' methods that make a typed array from another (`map`, `filter`, `toSorted`,
//! `toReversed`, `with`) or move its elements (`sort`, `copyWithin`). The new array is of the
//! receiver's type (`map` and `filter` ask its species). The elements are numbers or BigInts, so
//! reading one runs no JS; the callbacks, the conversions of the arguments and of what a callback
//! returns do.

use crate::array_sort::{comparator, merge_sort};
use crate::message_text;
use crate::typedarray::{of_values, relative, species_create, this_typed, this_typed_for, to_element};
use core::cmp::Ordering;
use tsundere_core::native::{Args, Cx, Elem, Handle, Throw};

/// A callback argument: a TypeError unless it is callable (V8's message for the typed arrays'
/// methods: "1 is not a function").
fn callback<'a>(cx: &mut Cx, f: &'a Handle) -> Result<&'a Handle, Throw> {
    if f.is_callable() {
        return Ok(f);
    }
    let text = message_text(cx, f)?;
    Err(cx.type_error(&format!("{text} is not a function")))
}

/// The elements of a typed array of `len` elements, in order.
fn elements(cx: &mut Cx, t: &Handle, len: usize) -> Result<Vec<Handle>, Throw> {
    (0..len as u64).map(|k| cx.get_index(t, k)).collect()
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

/// The numeric order of the default sort: ascending, -0 before +0, NaN last.
fn numeric(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => a.total_cmp(&b),
    }
}

/// The elements of a typed array of `elem` in TypedArray's SortCompare order: numeric (a BigInt's
/// by its value), or by the comparator (its result through ToNumber, NaN as 0), stable.
fn sorted(cx: &mut Cx, elem: Elem, values: Vec<Handle>, cmp: Option<&Handle>) -> Result<Vec<Handle>, Throw> {
    let order = match cmp {
        Some(f) => {
            let this = Handle::undefined();
            merge_sort(values.len(), |a, b| {
                let r = cx.call(f, &this, &[values[a].clone(), values[b].clone()])?;
                Ok(cx.to_number(&r)? < 0.0)
            })?
        }
        // An element of the BigInts' types is its word, whose order as a `u64` is the values' (each
        // was read from one), an `i64`'s with its sign bit flipped.
        None if elem.is_bigint() => {
            let flip = if elem == Elem::BigInt64 { 1 << 63 } else { 0 };
            let n: Vec<u64> = values.iter().map(|v| cx.bigint_word(v) ^ flip).collect();
            merge_sort(values.len(), |a, b| Ok(n[a] < n[b]))?
        }
        None => {
            let n: Vec<f64> = values.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect();
            merge_sort(values.len(), |a, b| Ok(numeric(n[a], n[b]) == Ordering::Less))?
        }
    };
    Ok(order.into_iter().map(|i| values[i].clone()).collect())
}

/// `sort(comparefn)`: the elements sorted in place; `this`.
pub fn sort(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cmp = comparator(cx, args.get(0))?;
    let (elem, len) = this_typed_for(cx, this, "sort")?;
    let values = elements(cx, this, len)?;
    for (k, v) in sorted(cx, elem, values, cmp)?.iter().enumerate() {
        cx.set_index(this, k as u64, v)?;
    }
    Ok(this.clone())
}

/// `toSorted(comparefn)`: a sorted copy.
pub fn to_sorted(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cmp = comparator(cx, args.get(0))?;
    let (elem, len) = this_typed_for(cx, this, "toSorted")?;
    let values = elements(cx, this, len)?;
    let values = sorted(cx, elem, values, cmp)?;
    of_values(cx, elem, &values)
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
