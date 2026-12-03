//! `sort` and `toSorted`: SortIndexedProperties with SortCompare. The values are read first,
//! sorted as a list (undefined last, never passed to the comparator), then written back (`sort`)
//! or made into a new array (`toSorted`).
//!
//! The sort is a merge sort of our own, stable as the spec requires, that stops at the first
//! comparator call that throws. Rust's `sort_by` cannot stop on an error, and may panic (which
//! aborts here) when a comparator is not a consistent order, which a JS comparator need not be
//! (`() => Math.random() - 0.5`): the spec only makes the resulting order implementation-defined.

use crate::array::{check_array_length, delete_index, with_capacity};
use crate::{message_text, this_object, to_object};
use core::cmp::Ordering;
use tsundere_core::native::{Args, Cx, Handle, Throw, Units};

/// The comparator argument: undefined (the default order) or a function, checked before
/// anything else is read (V8's message).
pub(crate) fn comparator<'a>(cx: &mut Cx, f: &'a Handle) -> Result<Option<&'a Handle>, Throw> {
    if f.is_undefined() {
        return Ok(None);
    }
    if f.is_callable() {
        return Ok(Some(f));
    }
    let text = message_text(cx, f)?;
    Err(cx.type_error(&format!("The comparison function must be either a function or undefined: {text}")))
}

/// `sort(comparefn)`: sorts the elements present in place and returns `this`; the indices that
/// were missing end up after them (deleted, as the spec does).
pub fn sort(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cmp = comparator(cx, args.get(0))?;
    let t = this_object(cx, this, "")?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let mut items = with_capacity(len);
    for k in 0..len {
        if cx.has_index(o, k)? {
            items.push(cx.get_index(o, k)?);
        }
    }
    let sorted = sort_values(cx, items, cmp)?;
    let count = sorted.len() as u64;
    for (j, v) in sorted.iter().enumerate() {
        cx.set_index(o, j as u64, v)?;
    }
    // The holes the values were taken from move to the end: deleted (from the top, so that an
    // array shrinks by its last element each time).
    for j in (count..len).rev() {
        delete_index(cx, o, j)?;
    }
    Ok(o.clone())
}

/// `toSorted(comparefn)`: a sorted copy; a missing index reads as undefined.
pub fn to_sorted(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let cmp = comparator(cx, args.get(0))?;
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    check_array_length(cx, len)?;
    let mut items = with_capacity(len);
    for k in 0..len {
        items.push(cx.get_index(o, k)?);
    }
    let sorted = sort_values(cx, items, cmp)?;
    Ok(cx.array(sorted))
}

/// The values in SortCompare's order: undefined last; the others by the comparator (its result
/// through ToNumber, NaN as 0), or by their strings' code units when there is none.
fn sort_values(cx: &mut Cx, items: Vec<Handle>, cmp: Option<&Handle>) -> Result<Vec<Handle>, Throw> {
    let (defined, undefined): (Vec<Handle>, Vec<Handle>) = items.into_iter().partition(|v| !v.is_undefined());
    let order = match cmp {
        Some(f) => {
            let this = Handle::undefined();
            merge_sort(defined.len(), |a, b| {
                let r = cx.call(f, &this, &[defined[a].clone(), defined[b].clone()])?;
                // NaN compares as 0 (equal), and `<` is false for it.
                Ok(cx.to_number(&r)? < 0.0)
            })?
        }
        None => {
            // ToString of each value once: the strings are what the default order compares.
            let mut keys = Vec::with_capacity(defined.len());
            for v in &defined {
                keys.push(cx.to_string(v)?);
            }
            let units = |i: usize| keys[i].as_units().expect("ToString makes a string");
            merge_sort(defined.len(), |a, b| Ok(compare_units(units(a), units(b)) == Ordering::Less))?
        }
    };
    let mut out = Vec::with_capacity(defined.len() + undefined.len());
    out.extend(order.into_iter().map(|i| defined[i].clone()));
    out.extend(undefined);
    Ok(out)
}

/// The order of `<` on strings: code unit by code unit, a prefix first.
fn compare_units(a: Units, b: Units) -> Ordering {
    match (a, b) {
        (Units::Narrow(x), Units::Narrow(y)) => x.cmp(y),
        (Units::Wide(x), Units::Wide(y)) => x.cmp(y),
        _ => {
            for i in 0..a.len().min(b.len()) {
                match a.at(i).cmp(&b.at(i)) {
                    Ordering::Equal => {}
                    o => return o,
                }
            }
            a.len().cmp(&b.len())
        }
    }
}

/// The indices `0..n` in a stable order of `before(x, y)` ("x goes strictly before y"): a
/// bottom-up merge sort over runs that insertion sort makes first. It stops at the first error
/// `before` returns, and never needs `before` to be a consistent order.
pub(crate) fn merge_sort(n: usize, mut before: impl FnMut(usize, usize) -> Result<bool, Throw>) -> Result<Vec<usize>, Throw> {
    const RUN: usize = 8;
    let mut a: Vec<usize> = (0..n).collect();
    // Insertion sort within each run: an element moves left past those it goes before.
    for start in (0..n).step_by(RUN) {
        let end = (start + RUN).min(n);
        for i in start + 1..end {
            let mut j = i;
            while j > start && before(a[j], a[j - 1])? {
                a.swap(j, j - 1);
                j -= 1;
            }
        }
    }
    let mut b = vec![0; n];
    let mut width = RUN;
    while width < n {
        for lo in (0..n).step_by(2 * width) {
            let mid = (lo + width).min(n);
            let hi = (lo + 2 * width).min(n);
            let (mut l, mut r) = (lo, mid);
            for slot in &mut b[lo..hi] {
                // The right element goes first only when it is strictly before: equal ones keep
                // their order.
                let take_right = l == mid || (r < hi && before(a[r], a[l])?);
                if take_right {
                    *slot = a[r];
                    r += 1;
                } else {
                    *slot = a[l];
                    l += 1;
                }
            }
        }
        core::mem::swap(&mut a, &mut b);
        width *= 2;
    }
    Ok(a)
}
