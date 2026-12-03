//! `Array.prototype`'s methods that read an array-like without changing it: `at`, `includes`,
//! `lastIndexOf`, the `find` family, `some`, `every`, `reduce`, `reduceRight`. Each follows the
//! spec's steps: the ones that skip missing indices ask HasProperty first (`some`, `every`,
//! `reduce`, `lastIndexOf`), the others read every index below the length (`find`, `includes`,
//! `at`), so a missing one reads as undefined.

use crate::{callback, this_object, to_object};
use tsundere_core::native::{Args, Cx, Handle, Throw};

/// `at(index)`: the element at `index`, from the end when negative; undefined outside.
pub fn at(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    let rel = cx.to_integer_or_infinity(args.get(0))?;
    let k = if rel >= 0.0 { rel } else { len as f64 + rel };
    if k < 0.0 || k >= len as f64 {
        return Ok(Handle::undefined());
    }
    cx.get_index(o, k as u64)
}

/// `includes(searchElement, fromIndex)`: whether an element from `fromIndex` on is
/// SameValueZero to `searchElement` (NaN is found, -0 finds 0). Missing indices read as
/// undefined.
pub fn includes(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    if len == 0 {
        return Ok(Handle::bool(false));
    }
    let n = cx.to_integer_or_infinity(args.get(1))?;
    let mut k = if n >= 0.0 { n.min(len as f64) as u64 } else { (len as f64 + n).max(0.0) as u64 };
    let search = args.get(0);
    while k < len {
        if search.same_value_zero(&cx.get_index(o, k)?) {
            return Ok(Handle::bool(true));
        }
        k += 1;
    }
    Ok(Handle::bool(false))
}

/// `lastIndexOf(searchElement, fromIndex)`: the last index at or before `fromIndex` (the last
/// one when it is not passed; from the end when negative) whose element is `=== searchElement`,
/// or -1. An undefined `fromIndex` that is passed is 0.
pub fn last_index_of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    let o = to_object(cx, this)?;
    let len = cx.length_of_array_like(o)?;
    if len == 0 {
        return Ok(Handle::int(-1));
    }
    let n = if args.len() > 1 { cx.to_integer_or_infinity(args.get(1))? } else { len as f64 - 1.0 };
    let mut k = if n >= 0.0 { n.min(len as f64 - 1.0) as i64 } else { (len as f64 + n).max(-1.0) as i64 };
    let search = args.get(0);
    while k >= 0 {
        let i = k as u64;
        if cx.has_index(o, i)? && search.strict_equals(&cx.get_index(o, i)?) {
            return Ok(Handle::integer(k));
        }
        k -= 1;
    }
    Ok(Handle::int(-1))
}

/// FindViaPredicate: the first index (the last one when `backward`) whose element makes
/// `predicate(element, index, o)` truthy, with that element. Every index below the length read
/// first is visited, present or not.
fn find_via(cx: &mut Cx, this: &Handle, args: Args, method: &str, backward: bool) -> Result<Option<(u64, Handle)>, Throw> {
    let t = this_object(cx, this, method)?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let f = callback(cx, args.get(0))?;
    let this_arg = args.get(1);
    for i in 0..len {
        let k = if backward { len - 1 - i } else { i };
        let v = cx.get_index(o, k)?;
        if cx.call(f, this_arg, &[v.clone(), Handle::integer(k as i64), t.object().clone()])?.to_boolean() {
            return Ok(Some((k, v)));
        }
    }
    Ok(None)
}

/// `find(predicate, thisArg)`: the first element `predicate` accepts, or undefined.
pub fn find(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(find_via(cx, this, args, "Array.prototype.find", false)?.map_or_else(Handle::undefined, |(_, v)| v))
}

/// `findIndex(predicate, thisArg)`: the index of the first element `predicate` accepts, or -1.
pub fn find_index(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::integer(find_via(cx, this, args, "Array.prototype.findIndex", false)?.map_or(-1, |(k, _)| k as i64)))
}

/// `findLast(predicate, thisArg)`: the last element `predicate` accepts, or undefined.
pub fn find_last(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(find_via(cx, this, args, "Array.prototype.findLast", true)?.map_or_else(Handle::undefined, |(_, v)| v))
}

/// `findLastIndex(predicate, thisArg)`: the index of the last element `predicate` accepts, or
/// -1.
pub fn find_last_index(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    Ok(Handle::integer(find_via(cx, this, args, "Array.prototype.findLastIndex", true)?.map_or(-1, |(k, _)| k as i64)))
}

/// `some` and `every`: whether `callbackfn(element, index, o)` is truthy for some element
/// present (`want` true), or falsy for none (`want` false); they stop at the first that decides.
fn test_each(cx: &mut Cx, this: &Handle, args: Args, method: &str, want: bool) -> Result<Handle, Throw> {
    let t = this_object(cx, this, method)?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let f = callback(cx, args.get(0))?;
    let this_arg = args.get(1);
    for k in 0..len {
        if cx.has_index(o, k)? {
            let v = cx.get_index(o, k)?;
            if cx.call(f, this_arg, &[v, Handle::integer(k as i64), t.object().clone()])?.to_boolean() == want {
                return Ok(Handle::bool(want));
            }
        }
    }
    Ok(Handle::bool(!want))
}

/// `some(callbackfn, thisArg)`.
pub fn some(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    test_each(cx, this, args, "Array.prototype.some", true)
}

/// `every(callbackfn, thisArg)`.
pub fn every(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    test_each(cx, this, args, "Array.prototype.every", false)
}

/// `reduce` and `reduceRight`: `callbackfn(accumulator, element, index, o)` over the elements
/// present, in order (backward for `reduceRight`), starting from `initialValue` when it is passed
/// and from the first element present otherwise (a TypeError when there is none).
fn fold(cx: &mut Cx, this: &Handle, args: Args, method: &str, backward: bool) -> Result<Handle, Throw> {
    let t = this_object(cx, this, method)?;
    let o = t.read();
    let len = cx.length_of_array_like(o)?;
    let f = callback(cx, args.get(0))?;
    const EMPTY: &str = "Reduce of empty array with no initial value";
    if len == 0 && args.len() < 2 {
        return Err(cx.type_error(EMPTY));
    }
    let index = |i: u64| if backward { len - 1 - i } else { i };
    let mut i = 0;
    let mut acc = if args.len() >= 2 {
        args.get(1).clone()
    } else {
        loop {
            if i >= len {
                return Err(cx.type_error(EMPTY));
            }
            let k = index(i);
            i += 1;
            if cx.has_index(o, k)? {
                break cx.get_index(o, k)?;
            }
        }
    };
    let undefined = Handle::undefined();
    while i < len {
        let k = index(i);
        if cx.has_index(o, k)? {
            let v = cx.get_index(o, k)?;
            acc = cx.call(f, &undefined, &[acc, v, Handle::integer(k as i64), t.object().clone()])?;
        }
        i += 1;
    }
    Ok(acc)
}

/// `reduce(callbackfn, initialValue)`.
pub fn reduce(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    fold(cx, this, args, "Array.prototype.reduce", false)
}

/// `reduceRight(callbackfn, initialValue)`.
pub fn reduce_right(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    fold(cx, this, args, "Array.prototype.reduceRight", true)
}
