//! The `Set.prototype` methods that combine a set with another set-like object (ES2025):
//! `union`, `intersection`, `difference`, `symmetricDifference`, `isSubsetOf`, `isSupersetOf`,
//! `isDisjointFrom`.
//!
//! The other argument is anything with a `size`, a `has` and a `keys` (GetSetRecord), read once
//! each, in that order. Which side a method walks follows the spec: the receiver when it is the
//! smaller (calling `other.has` for each of its values), else `other.keys()`'s iterator. The
//! receiver is walked with a cursor of its table, as `forEach` walks it, since `has` can change
//! it; a result is a new table, made a `Set` at the end (never the receiver's subclass, as JS
//! has it).

use crate::collection::{Table, canonical};
use tsundere_core::native::collection::SetData;
use crate::set::{new_set, next_value, with_set};
use tsundere_core::native::{Args, Cx, Handle, Throw};

/// GetSetRecord(other): what the methods read of their argument.
struct SetRecord {
    obj: Handle,
    /// ToIntegerOrInfinity of its `size`: an integer or +Infinity.
    size: f64,
    has: Handle,
    keys: Handle,
}

/// GetSetRecord(other), with V8's messages naming `method`.
fn set_record(cx: &mut Cx, other: &Handle, method: &str) -> Result<SetRecord, Throw> {
    if !other.is_object() {
        return Err(cx.type_error(&format!("{method} argument must be an object")));
    }
    let raw = cx.get(other, "size")?;
    let num = cx.to_number(&raw)?;
    if num.is_nan() {
        return Err(cx.type_error("The .size property is NaN"));
    }
    let size = tsundere_core::number::to_integer_or_infinity(num);
    if size < 0.0 {
        let text = cx.to_rust_string(&Handle::number(size))?;
        return Err(cx.range_error(&format!("'{text}' is an invalid size")));
    }
    let has = cx.get(other, "has")?;
    if !has.is_callable() {
        return Err(cx.type_error("string \"has\" is not a function"));
    }
    let keys = cx.get(other, "keys")?;
    if !keys.is_callable() {
        return Err(cx.type_error("string \"keys\" is not a function"));
    }
    Ok(SetRecord { obj: other.clone(), size, has, keys })
}

/// The receiver's size, which also checks that it is a set. Each method checks first, then
/// reads its argument (whose getters can change the receiver), then takes the size it compares.
fn this_size(cx: &mut Cx, this: &Handle, method: &str) -> Result<usize, Throw> {
    with_set(cx, this, method, |t| t.len())
}

/// `other.has(v)`, as a boolean.
fn other_has(cx: &mut Cx, rec: &SetRecord, v: &Handle) -> Result<bool, Throw> {
    Ok(cx.call(&rec.has, &rec.obj, &[v.clone()])?.to_boolean())
}

/// Whether the set `s` has `v`.
fn set_has(cx: &mut Cx, s: &Handle, v: &Handle) -> bool {
    cx.with_data(s, |d: &mut SetData| d.0.has(v)).unwrap_or(false)
}

/// `f(value)` for each value of the set `this` (checked already) as JS walks it (a value added
/// meanwhile is visited), until `f` gives false: whether it never did.
fn each_value(cx: &mut Cx, this: &Handle, mut f: impl FnMut(&mut Cx, Handle) -> Result<bool, Throw>) -> Result<bool, Throw> {
    let Some(cursor) = cx.with_data(this, |d: &mut SetData| d.0.cursor()) else { return Ok(true) };
    while let Some(v) = next_value(cx, this, &cursor) {
        if !f(cx, v)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// GetIteratorFromMethod(other, keys), its first half: the iterator `keys()` returns.
fn keys_iterator(cx: &mut Cx, rec: &SetRecord) -> Result<Handle, Throw> {
    let it = cx.call(&rec.keys, &rec.obj, &[])?;
    if !it.is_object() {
        return Err(cx.type_error("Result of the keys method is not an object"));
    }
    Ok(it)
}

/// `f(key)` for each key the iterator `it` gives (-0 as +0), until `f` gives false, which
/// closes the iterator (IteratorClose, as a `break` does): whether it never did.
fn each_key(cx: &mut Cx, it: &Handle, mut f: impl FnMut(&mut Cx, Handle) -> Result<bool, Throw>) -> Result<bool, Throw> {
    // `iterate` asks the iterable for its iterator: the iterator itself, through
    // %IteratorPrototype%[Symbol.iterator] (which returns `this`).
    let same = cx.function("", crate::iterator::iterator_self, 0);
    let mut all = true;
    cx.iterate(it, same, |cx, k| {
        all = f(cx, canonical(k))?;
        Ok(all)
    })?;
    Ok(all)
}

/// Adds `v` to the result table `t` (a value it has stays where it is).
fn add(cx: &mut Cx, t: &mut Table, v: Handle) -> Result<(), Throw> {
    match t.set(v, Handle::undefined()) {
        Ok(_) => Ok(()),
        Err(_) => Err(cx.range_error("Set maximum size exceeded")),
    }
}

/// `union(other)`: a new set of the receiver's values, then `other`'s keys it lacks.
pub fn union(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    const M: &str = "Set.prototype.union";
    this_size(cx, this, M)?;
    let rec = set_record(cx, args.get(0), M)?;
    let it = keys_iterator(cx, &rec)?;
    let mut result = with_set(cx, this, M, |t| t.copy())?;
    each_key(cx, &it, |cx, k| add(cx, &mut result, k).map(|_| true))?;
    Ok(new_set(cx, result))
}

/// `intersection(other)`: a new set of the receiver's values `other` has, in the order of the
/// side walked.
pub fn intersection(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    const M: &str = "Set.prototype.intersection";
    this_size(cx, this, M)?;
    let rec = set_record(cx, args.get(0), M)?;
    let size = this_size(cx, this, M)?;
    let mut result = Table::new();
    if size as f64 <= rec.size {
        each_value(cx, this, |cx, v| {
            if other_has(cx, &rec, &v)? {
                add(cx, &mut result, v)?;
            }
            Ok(true)
        })?;
    } else {
        let it = keys_iterator(cx, &rec)?;
        each_key(cx, &it, |cx, k| {
            if set_has(cx, this, &k) {
                add(cx, &mut result, k)?;
            }
            Ok(true)
        })?;
    }
    Ok(new_set(cx, result))
}

/// `difference(other)`: a new set of the receiver's values `other` does not have.
pub fn difference(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    const M: &str = "Set.prototype.difference";
    this_size(cx, this, M)?;
    let rec = set_record(cx, args.get(0), M)?;
    let mut result = with_set(cx, this, M, |t| t.copy())?;
    if result.len() as f64 <= rec.size {
        // The copy is walked: what `has` does to the receiver changes nothing here.
        let cursor = result.cursor();
        while let Some(v) = result.next(&cursor).map(|(k, _)| k.clone()) {
            if other_has(cx, &rec, &v)? {
                result.delete(&v);
            }
        }
    } else {
        let it = keys_iterator(cx, &rec)?;
        each_key(cx, &it, |_, k| {
            result.delete(&k);
            Ok(true)
        })?;
    }
    Ok(new_set(cx, result))
}

/// `symmetricDifference(other)`: a new set of the values in exactly one of the two.
pub fn symmetric_difference(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    const M: &str = "Set.prototype.symmetricDifference";
    this_size(cx, this, M)?;
    let rec = set_record(cx, args.get(0), M)?;
    let it = keys_iterator(cx, &rec)?;
    let mut result = with_set(cx, this, M, |t| t.copy())?;
    each_key(cx, &it, |cx, k| {
        let in_result = result.has(&k);
        if set_has(cx, this, &k) {
            if in_result {
                result.delete(&k);
            }
        } else if !in_result {
            add(cx, &mut result, k)?;
        }
        Ok(true)
    })?;
    Ok(new_set(cx, result))
}

/// `isSubsetOf(other)`: whether `other` has every value of the receiver.
pub fn is_subset_of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    const M: &str = "Set.prototype.isSubsetOf";
    this_size(cx, this, M)?;
    let rec = set_record(cx, args.get(0), M)?;
    let size = this_size(cx, this, M)?;
    if size as f64 > rec.size {
        return Ok(Handle::bool(false));
    }
    let all = each_value(cx, this, |cx, v| other_has(cx, &rec, &v))?;
    Ok(Handle::bool(all))
}

/// `isSupersetOf(other)`: whether the receiver has every key of `other`.
pub fn is_superset_of(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    const M: &str = "Set.prototype.isSupersetOf";
    this_size(cx, this, M)?;
    let rec = set_record(cx, args.get(0), M)?;
    let size = this_size(cx, this, M)?;
    if (size as f64) < rec.size {
        return Ok(Handle::bool(false));
    }
    let it = keys_iterator(cx, &rec)?;
    let all = each_key(cx, &it, |cx, k| Ok(set_has(cx, this, &k)))?;
    Ok(Handle::bool(all))
}

/// `isDisjointFrom(other)`: whether the two have no value in common.
pub fn is_disjoint_from(cx: &mut Cx, this: &Handle, args: Args) -> Result<Handle, Throw> {
    const M: &str = "Set.prototype.isDisjointFrom";
    this_size(cx, this, M)?;
    let rec = set_record(cx, args.get(0), M)?;
    let size = this_size(cx, this, M)?;
    let disjoint = if size as f64 <= rec.size {
        each_value(cx, this, |cx, v| Ok(!other_has(cx, &rec, &v)?))?
    } else {
        let it = keys_iterator(cx, &rec)?;
        each_key(cx, &it, |cx, k| Ok(!set_has(cx, this, &k)))?
    };
    Ok(Handle::bool(disjoint))
}
