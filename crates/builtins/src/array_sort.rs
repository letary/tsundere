//! `sort` and `toSorted`: SortIndexedProperties with SortCompare. The values are read first,
//! sorted as a list (undefined last, never passed to the comparator), then written back (`sort`)
//! or made into a new array (`toSorted`).
//!
//! The sort is a merge sort of our own, stable as the spec requires, that stops at the first
//! comparator call that throws. Rust's `sort_by` cannot stop on an error, and may panic (which
//! aborts here) when a comparator is not a consistent order, which a JS comparator need not be
//! (`() => Math.random() - 0.5`): the spec only makes the resulting order implementation-defined.
//!
//! Numbers are sorted without a call or a string per comparison where that answers every
//! comparison as before: by their difference when the comparator is `(a, b) => a - b` or `b - a`
//! (`Cx::difference_comparator`), by their text made on the stack in the default order. The same
//! merge sort asks the same questions in the same order and gets the same answers, so the order is
//! the one the calls or the strings give, to the last NaN.

use crate::array::{check_array_length, delete_index, with_capacity};
use crate::{message_text, this_object, to_object};
use core::cmp::Ordering;
use tsundere_core::native::{Args, Cx, Difference, Handle, NUMBER_TEXT_MAX, Throw, Units};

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

/// `values` in the order of the comparator `f` (SortCompare: its result through ToNumber, NaN as
/// 0), stable; the first exception it raises stops the sort.
pub(crate) fn sort_by_comparator(cx: &mut Cx, values: Vec<Handle>, f: &Handle) -> Result<Vec<Handle>, Throw> {
    if let Some(d) = cx.difference_comparator(f)
        && values.iter().all(Handle::is_number)
    {
        return sort_by_difference(values, d);
    }
    let this = Handle::undefined();
    merge_sort(values, |a, b| {
        let r = cx.call(f, &this, &[a.clone(), b.clone()])?;
        // NaN compares as 0 (equal), and `<` is false for it.
        Ok(cx.to_number(&r)? < 0.0)
    })
}

/// `values`, every one a number, in the order of a comparator that returns their difference
/// (`Difference`): what each of its calls would answer, `x - y` (or `y - x`) of the two doubles
/// below 0 (a NaN difference is not, as ToNumber's NaN is not), computed here, and asked by the
/// same merge sort in the same order as the calls would be.
fn sort_by_difference(values: Vec<Handle>, d: Difference) -> Result<Vec<Handle>, Throw> {
    let keyed: Vec<(f64, Handle)> = values.into_iter().map(|v| (v.as_f64().unwrap_or(f64::NAN), v)).collect();
    let sorted = match d {
        Difference::Ascending => merge_sort(keyed, |x, y| Ok(x.0 - y.0 < 0.0))?,
        Difference::Descending => merge_sort(keyed, |x, y| Ok(y.0 - x.0 < 0.0))?,
    };
    Ok(sorted.into_iter().map(|(_, v)| v).collect())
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
    let mut out = match cmp {
        Some(f) => sort_by_comparator(cx, defined, f)?,
        None => sort_by_strings(cx, defined)?,
    };
    out.extend(undefined);
    Ok(out)
}

/// The default order: by the values' strings, code unit by code unit. ToString of each value once,
/// each sorted with its value; numbers, whose ToString runs no code, by their text without a
/// string made: an int32's by `int_key`, any other's by `text_key` (ASCII, whose bytes are its
/// code units).
fn sort_by_strings(cx: &mut Cx, defined: Vec<Handle>) -> Result<Vec<Handle>, Throw> {
    if defined.iter().all(|v| v.as_int_held().is_some()) {
        let keyed: Vec<(u64, Handle)> = defined.into_iter().map(|v| (int_key(v.as_int_held().unwrap_or(0)), v)).collect();
        let keyed = merge_sort(keyed, |x, y| Ok(x.0 < y.0))?;
        return Ok(keyed.into_iter().map(|(_, v)| v).collect());
    }
    if defined.iter().all(Handle::is_number) {
        let mut keyed = Vec::with_capacity(defined.len());
        for v in defined {
            let key = cx.with_number_text(&v, text_key).unwrap_or_default();
            keyed.push((key, v));
        }
        let keyed = merge_sort(keyed, |x, y| Ok(x.0 < y.0))?;
        return Ok(keyed.into_iter().map(|(_, v)| v).collect());
    }
    let mut keyed = Vec::with_capacity(defined.len());
    for v in defined {
        keyed.push((cx.to_string(&v)?, v));
    }
    let keyed = merge_sort(keyed, string_before)?;
    Ok(keyed.into_iter().map(|(_, v)| v).collect())
}

/// A number in the order of its ToString text, an int32's: what `<` of two keys says is what `<`
/// of the two texts says, and equal keys are equal texts. A text is `-` (below every digit) for a
/// negative number, then the digits of its magnitude, at most 10. Those digits padded with zeros
/// to 10 compare as the digits do where they differ, and where one text is the other followed by
/// zeros they are equal: the shorter text, the prefix, goes first, so the count of digits decides
/// last. `sign << 40 | padded << 4 | count`: the padded digits are below 10^10 < 2^34.
#[inline(always)]
fn int_key(i: i32) -> u64 {
    const POW10: [u64; 11] = [1, 10, 100, 1_000, 10_000, 100_000, 1_000_000, 10_000_000, 100_000_000, 1_000_000_000, 10_000_000_000];
    let n = i.unsigned_abs() as u64;
    // `| 1` keeps the count of digits (no power of ten above 1 is odd) and makes 0 one digit.
    let count = (n | 1).ilog10() as usize + 1;
    ((i >= 0) as u64) << 40 | (n * POW10[10 - count]) << 4 | count as u64
}

/// A number's ToString text as a key in its order: the bytes padded with zeros to 32, as four
/// big-endian words. No byte of the text is zero, so the first place two keys differ is the first
/// place their texts do, or where the shorter one ends (its zero below any byte): `<` of the words
/// in order is `<` of the texts, and equal keys are equal texts.
fn text_key(text: &[u8]) -> [u64; 4] {
    const _: () = assert!(NUMBER_TEXT_MAX <= 32);
    let mut bytes = [0u8; 32];
    bytes[..text.len()].copy_from_slice(text);
    core::array::from_fn(|w| u64::from_be_bytes(core::array::from_fn(|j| bytes[8 * w + j])))
}

/// The default order of (string, value) pairs: the strings', whatever the values. A function
/// inlined where the sort asks it (a closure was called out of line from the sort's loops).
#[inline(always)]
fn string_before(a: &(Handle, Handle), b: &(Handle, Handle)) -> Result<bool, Throw> {
    let (Some(x), Some(y)) = (a.0.as_units(), b.0.as_units()) else { unreachable!("ToString makes a string") };
    Ok(compare_units(x, y) == Ordering::Less)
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

/// `v` in a stable order of `before(x, y)` ("x goes strictly before y"): a bottom-up merge sort
/// over runs, as TimSort finds them. It stops at the first error `before` returns (the values are
/// dropped), and never needs `before` to be a consistent order: whatever it answers, each value is
/// moved exactly once per pass and the indices stay within their runs.
///
/// - **Runs** are the input's own: ascending, or strictly descending and reversed (no two of
///   its values are equal, so reversing keeps equal values in order), made at least `MIN_RUN`
///   long by insertion. A sorted or reversed input is one run, n - 1 comparisons.
/// - **Merges** of two neighbouring runs: none when the right one's first value does not go
///   before the left one's last (one comparison); else the left values no right one goes before
///   and the right values that go after every left one stay where they are when both runs are
///   long, found by galloping from the runs' ends (a few comparisons), and only the values
///   between are merged.
/// - **Values move**, by swaps with what the other buffer holds, so that a comparison reads two
///   values next to the ones it read before, not through an index into a list of them.
pub(crate) fn merge_sort<T: Default>(mut a: Vec<T>, mut before: impl FnMut(&T, &T) -> Result<bool, Throw>) -> Result<Vec<T>, Throw> {
    const MIN_RUN: usize = 8;
    let n = a.len();
    // Where each run ends.
    let mut ends = Vec::new();
    let mut start = 0;
    while start < n {
        let mut end = start + 1;
        // An ascending run ended because `a[end]` goes before `a[end - 1]`: the insertion of
        // `a[end]` starts with that answer.
        let mut known = false;
        if end < n {
            let descending = ask(&mut before, &a[end], &a[start])?;
            end += 1;
            while end < n {
                if ask(&mut before, &a[end], &a[end - 1])? != descending {
                    known = !descending;
                    break;
                }
                end += 1;
            }
            if descending {
                a[start..end].reverse();
            }
        }
        // Insertion up to the shortest run: a value moves left past those it goes before.
        let want = (start + MIN_RUN).min(n);
        while end < want {
            let mut j = end;
            if known {
                a.swap(j, j - 1);
                j -= 1;
                known = false;
            }
            while j > start && before(&a[j], &a[j - 1])? {
                a.swap(j, j - 1);
                j -= 1;
            }
            end += 1;
        }
        ends.push(end);
        start = end;
    }
    // Each pass merges pairs of neighbouring runs of `a` into `b`.
    let mut b: Vec<T> = Vec::new();
    while ends.len() > 1 {
        if b.is_empty() {
            b = (0..n).map(|_| T::default()).collect();
        }
        let mut merged = Vec::with_capacity(ends.len().div_ceil(2));
        let mut lo = 0;
        for pair in ends.chunks(2) {
            let hi = pair[pair.len() - 1];
            if pair.len() == 2 {
                merge(&mut a, &mut b, lo, pair[0], hi, &mut before)?;
            } else {
                move_range(&mut a, &mut b, lo, hi);
            }
            merged.push(hi);
            lo = hi;
        }
        core::mem::swap(&mut a, &mut b);
        ends = merged;
    }
    Ok(a)
}

/// `before(x, y)` where the sort asks it seldom in random input (finding runs, a merge's first and
/// trimming comparisons), out of line, so that `before` stays inlined into the two loops that ask
/// it most (the insertion and the merge).
#[inline(never)]
fn ask<T>(before: &mut impl FnMut(&T, &T) -> Result<bool, Throw>, x: &T, y: &T) -> Result<bool, Throw> {
    before(x, y)
}

/// Moves `a[lo..hi]` to `b[lo..hi]` (swapping what `b` held there in).
fn move_range<T>(a: &mut [T], b: &mut [T], lo: usize, hi: usize) {
    for (x, y) in b[lo..hi].iter_mut().zip(&mut a[lo..hi]) {
        core::mem::swap(x, y);
    }
}

/// Merges the sorted runs `a[lo..mid]` and `a[mid..hi]` (neither empty) into `b[lo..hi]`, stable
/// (see `merge_sort`). Inlined: its loop is where `before` is asked most.
#[inline(always)]
fn merge<T>(a: &mut [T], b: &mut [T], lo: usize, mid: usize, hi: usize, before: &mut impl FnMut(&T, &T) -> Result<bool, Throw>) -> Result<(), Throw> {
    if !ask(before, &a[mid], &a[mid - 1])? {
        move_range(a, b, lo, hi);
        return Ok(());
    }
    // Two short runs are merged whole: in random input most merges are of short runs, and the
    // values that stay are few there (galloping on every merge: 3% more comparisons in all).
    const GALLOP_MIN: usize = 128;
    let (l0, r1) = if mid - lo < GALLOP_MIN || hi - mid < GALLOP_MIN { (lo, hi) } else { trim(a, lo, mid, hi, before)? };
    move_range(a, b, lo, l0);
    move_range(a, b, r1, hi);
    let (mut l, mut r) = (l0, mid);
    for slot in &mut b[l0..r1] {
        // The right value goes first only when it is strictly before: equal ones keep their order.
        let take_right = l == mid || (r < r1 && before(&a[r], &a[l])?);
        if take_right {
            core::mem::swap(slot, &mut a[r]);
            r += 1;
        } else {
            core::mem::swap(slot, &mut a[l]);
            l += 1;
        }
    }
    Ok(())
}

/// The part of the runs `a[lo..mid]` and `a[mid..hi]` a merge must interleave, `l0..r1`, when the
/// right run's first value goes before the left run's last: the values outside it are in place.
fn trim<T>(a: &[T], lo: usize, mid: usize, hi: usize, before: &mut impl FnMut(&T, &T) -> Result<bool, Throw>) -> Result<(usize, usize), Throw> {
    // The first left value the right run's first goes before (it goes before `a[mid - 1]`): the
    // ones ahead of it go before every right value, or tie with it and stay ahead.
    let l0 = {
        let pivot = &a[mid];
        let (mut l, mut h) = gallop(lo, mid - 1, |x| ask(before, pivot, &a[x]))?;
        while l < h {
            let m = l + (h - l) / 2;
            if ask(before, pivot, &a[m])? { h = m } else { l = m + 1 }
        }
        l
    };
    // The first right value that does not go before the left run's last (`a[mid]` does): from
    // there on they go after every left value, or tie with the last and stay after it. Galloping
    // from the end, on the mirror of the run.
    let r1 = {
        let pivot = &a[mid - 1];
        let (mut l, mut h) = gallop_back(mid, hi, |y| Ok(!ask(before, &a[y], pivot)?))?;
        while l < h {
            let m = l + (h - l) / 2;
            if !ask(before, &a[m], pivot)? { h = m } else { l = m + 1 }
        }
        l
    };
    Ok((l0, r1))
}

/// Where the first `x` in `lo..=last` with `p(x)` is, `p(last)` holding: `p` asked at `lo`, then
/// 1, 3, 7, ... past the last place asked, until it holds, so the answer lies in the range
/// returned (for a binary search to finish): about twice the logarithm of its distance from `lo`.
fn gallop(lo: usize, last: usize, mut p: impl FnMut(usize) -> Result<bool, Throw>) -> Result<(usize, usize), Throw> {
    let (mut from, mut step) = (lo, 1);
    loop {
        let x = from + step - 1;
        if x >= last {
            return Ok((from, last));
        }
        if p(x)? {
            return Ok((from, x));
        }
        from = x + 1;
        step *= 2;
    }
}

/// Where the first `y` in `first..end` with `q(y)` is, given that `q` does not hold at `first` (or
/// `end` when it holds nowhere): `q` asked at `end - 1`, `end - 2`, `end - 4`, ... until it fails,
/// so the answer lies in the range returned.
fn gallop_back(first: usize, end: usize, mut q: impl FnMut(usize) -> Result<bool, Throw>) -> Result<(usize, usize), Throw> {
    let (mut to, mut step) = (end, 1);
    loop {
        if to <= first + step {
            return Ok((first + 1, to));
        }
        let y = to - step;
        if !q(y)? {
            return Ok((y + 1, to));
        }
        to = y;
        step *= 2;
    }
}
