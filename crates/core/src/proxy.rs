//! Proxies: objects whose property operations are their handler's traps.
//!
//! A proxy is a cell of its own kind (`object::Proxy`) with the one shape all proxies have,
//! which has no keys and proves no cache: every operation on a proxy therefore falls to a
//! generic path, and each generic path asks here first (`get`, `set`, `has`, `delete`, `call`,
//! `construct`). A trap is looked up on the handler each time and called as a nested run; an
//! operation whose trap the handler does not have goes to the target, through the same generic
//! paths any object's take.
//!
//! What is not a proxy's: the listing of keys (`Object.keys`, `for..in`, a spread, JSON,
//! `Object.getOwnPropertyNames`, `Reflect.ownKeys`), the prototype (`instanceof`,
//! `Object.getPrototypeOf` and `setPrototypeOf`), the attributes (`getOwnPropertyDescriptor`,
//! `defineProperty`) and closing (`preventExtensions`, `seal`, `freeze`, `isExtensible` and the
//! tests) are the target's, done to it without a trap (`target_of`: `ownKeys`,
//! `getPrototypeOf`, `setPrototypeOf`, `getOwnPropertyDescriptor`, `defineProperty`,
//! `preventExtensions` and `isExtensible` are never called; `descriptor.rs`, `closing.rs`); the
//! values a listing then reads go through `get`. A proxy on a prototype chain is not consulted
//! (a lookup that reaches one finds nothing). The invariants JS checks on what a trap returns
//! are not checked.
//!
//! A revoked proxy (`Proxy.revocable`) has `hdr.b` = 1 and has let go of its handler: every trap
//! lookup is the TypeError JS raises for it. The paths above that go to the target without a
//! trap still find it (it is kept), where JS raises the same TypeError.

use crate::interp::{delete_key, get_elem_slow, set_elem_slow};
use crate::js::Js;
use crate::object::{Header, KIND_PROXY, Obj, Proxy, decref, decref_if_heap, incref, is_callable};
use crate::rt::{self, RootKind};
use crate::value::Value;

/// Whether `v` is a proxy.
#[inline(always)]
pub(crate) unsafe fn is_proxy(v: Value) -> bool {
    unsafe { v.is_object() && (*v.ptr::<Header>()).kind == KIND_PROXY }
}

/// `v`, or the object a proxy stands for (the target of the target, to the end): what the
/// operations that have no trap here read.
#[inline]
pub(crate) unsafe fn target_of(mut v: Value) -> Value {
    unsafe {
        while is_proxy(v) {
            v = (*v.ptr::<Proxy>()).target;
        }
        v
    }
}

/// `new Proxy(target, handler)` (both borrowed, both objects): owned.
pub(crate) unsafe fn new(target: Value, handler: Value) -> Value {
    unsafe {
        let r = rt::rt();
        if (*r).proxy_shape.is_null() {
            (*r).proxy_shape = rt::root(core::ptr::null_mut(), 0, RootKind::Proxy, false);
        }
        incref(target);
        incref(handler);
        let p = rt::alloc(size_of::<Proxy>()) as *mut Proxy;
        let callable = is_callable(target.ptr());
        p.write(Proxy {
            obj: Obj { hdr: Header { rc: 1, kind: KIND_PROXY, a: callable as u8, b: 0, c: 0 }, shape: (*r).proxy_shape },
            extra: core::ptr::null_mut(),
            target,
            handler,
        });
        Value::object(p as *const Header)
    }
}

/// Revokes the proxy `pv` (`Proxy.revocable`'s function): its handler is released (null), and
/// every operation that asks for a trap raises from now on. Whether `pv` is a proxy.
pub(crate) unsafe fn revoke(pv: Value) -> bool {
    unsafe {
        if !is_proxy(pv) {
            return false;
        }
        let p = pv.ptr::<Proxy>();
        (*p).obj.hdr.b = 1;
        decref_if_heap(core::mem::replace(&mut (*p).handler, Value::NULL));
        true
    }
}

/// The handler's trap named `name`, owned: `Ok(None)` when it has none (undefined or null);
/// `Err` with the exception pending (the proxy is revoked, reading the trap threw, or it is not a
/// function).
unsafe fn trap(js: Js, p: *mut Proxy, name: u32) -> Result<Option<Value>, ()> {
    unsafe {
        if (*p).obj.hdr.b != 0 {
            js.type_error(&format!("Cannot perform '{}' on a proxy that has been revoked", rt::atom_name(name)));
            return Err(());
        }
        let t = crate::interp::get_atom(js, (*p).handler, name);
        if t == Value::EXCEPTION {
            return Err(());
        }
        if t == Value::UNDEFINED || t == Value::NULL {
            return Ok(None);
        }
        if !t.is_object() || !is_callable(t.ptr()) {
            let msg = format!("{} is not a function", crate::error::describe(t));
            decref_if_heap(t);
            js.type_error(&msg);
            return Err(());
        }
        Ok(Some(t))
    }
}

/// A property key as the value a trap is given: a symbol as it is, anything else its string
/// (`p[0]` asks for "0"). Owned, or `EXCEPTION`.
unsafe fn key_value(js: Js, key: Value) -> Value {
    unsafe {
        if key.is_symbol() {
            return key;
        }
        if key.is_string() {
            incref(key);
            return key;
        }
        match crate::string::convert::to_string(js, key) {
            Ok(s) => s,
            Err(_) => Value::EXCEPTION,
        }
    }
}

/// `p[key]` read for `receiver`: the `get` trap, or the target's property. Owned, or
/// `EXCEPTION`.
pub(crate) unsafe fn get(js: Js, pv: Value, key: Value, receiver: Value) -> Value {
    unsafe {
        let p = pv.ptr::<Proxy>();
        let Ok(t) = trap(js, p, rt::ATOM_GET) else { return Value::EXCEPTION };
        let Some(t) = t else { return get_elem_slow(js, (*p).target, key) };
        let k = key_value(js, key);
        if k == Value::EXCEPTION {
            decref(t);
            return k;
        }
        let r = js.call(t, (*p).handler, &[(*p).target, k, receiver]);
        decref(t);
        decref_if_heap(k);
        r
    }
}

/// A key given as an atom, as the value the operations here take (owned; a symbol is an
/// immediate).
unsafe fn atom_key(atom: u32) -> Value {
    if rt::is_symbol_key(atom) { Value::symbol(atom) } else { rt::atom_string(atom) }
}

/// `get` for a key that is an atom.
pub(crate) unsafe fn get_atom(js: Js, pv: Value, atom: u32, receiver: Value) -> Value {
    unsafe {
        let k = atom_key(atom);
        let r = get(js, pv, k, receiver);
        decref_if_heap(k);
        r
    }
}

/// `set` for a key that is an atom.
pub(crate) unsafe fn set_atom(js: Js, pv: Value, atom: u32, v: Value) -> Value {
    unsafe {
        let k = atom_key(atom);
        let r = set(js, pv, k, v);
        decref_if_heap(k);
        r
    }
}

/// `delete` for a key that is an atom.
pub(crate) unsafe fn delete_atom(js: Js, pv: Value, atom: u32) -> Value {
    unsafe {
        let k = atom_key(atom);
        let r = delete(js, pv, k);
        decref_if_heap(k);
        r
    }
}

/// `p[key] = v`: the `set` trap (a falsy answer is a TypeError: modules are strict code), or the
/// target's property. `UNDEFINED`, or `EXCEPTION`.
pub(crate) unsafe fn set(js: Js, pv: Value, key: Value, v: Value) -> Value {
    unsafe {
        let p = pv.ptr::<Proxy>();
        let Ok(t) = trap(js, p, rt::ATOM_SET) else { return Value::EXCEPTION };
        let Some(t) = t else { return set_elem_slow(js, (*p).target, key, v) };
        let k = key_value(js, key);
        if k == Value::EXCEPTION {
            decref(t);
            return k;
        }
        let r = js.call(t, (*p).handler, &[(*p).target, k, v, pv]);
        decref(t);
        if r == Value::EXCEPTION {
            decref_if_heap(k);
            return r;
        }
        let ok = crate::interp::truthy(r);
        decref_if_heap(r);
        let out = if ok {
            Value::UNDEFINED
        } else {
            js.type_error(&format!("'set' on proxy: trap returned falsish for property '{}'", crate::error::describe(k)))
        };
        decref_if_heap(k);
        out
    }
}

/// `key in p`: the `has` trap, or the target's answer. A boolean, or `EXCEPTION`.
pub(crate) unsafe fn has(js: Js, pv: Value, key: Value) -> Value {
    unsafe {
        let p = pv.ptr::<Proxy>();
        let Ok(t) = trap(js, p, rt::ATOM_HAS) else { return Value::EXCEPTION };
        let Some(t) = t else { return crate::interp::has_key(js, key, (*p).target) };
        let k = key_value(js, key);
        if k == Value::EXCEPTION {
            decref(t);
            return k;
        }
        let r = js.call(t, (*p).handler, &[(*p).target, k]);
        decref(t);
        decref_if_heap(k);
        if r == Value::EXCEPTION {
            return r;
        }
        let b = crate::interp::truthy(r);
        decref_if_heap(r);
        Value::bool(b)
    }
}

/// `delete p[key]`: the `deleteProperty` trap (a falsy answer is a TypeError), or the target's.
/// `TRUE`, or `EXCEPTION`.
pub(crate) unsafe fn delete(js: Js, pv: Value, key: Value) -> Value {
    unsafe {
        let p = pv.ptr::<Proxy>();
        let Ok(t) = trap(js, p, rt::ATOM_DELETE_PROPERTY) else { return Value::EXCEPTION };
        let Some(t) = t else { return delete_key(js, (*p).target, key) };
        let k = key_value(js, key);
        if k == Value::EXCEPTION {
            decref(t);
            return k;
        }
        let r = js.call(t, (*p).handler, &[(*p).target, k]);
        decref(t);
        if r == Value::EXCEPTION {
            decref_if_heap(k);
            return r;
        }
        let ok = crate::interp::truthy(r);
        decref_if_heap(r);
        let out = if ok {
            Value::TRUE
        } else {
            js.type_error(&format!("'deleteProperty' on proxy: trap returned falsish for property '{}'", crate::error::describe(k)))
        };
        decref_if_heap(k);
        out
    }
}

/// A call of the proxy `pv` with `this` and `args` (all borrowed): the `apply` trap, given the
/// arguments as an array, or a call of the target. Owned, or `EXCEPTION`.
pub(crate) unsafe fn call(js: Js, pv: Value, this: Value, args: &[Value]) -> Value {
    unsafe {
        let p = pv.ptr::<Proxy>();
        if (*p).obj.hdr.a == 0 {
            return js.type_error(&format!("{} is not a function", crate::error::describe(pv)));
        }
        let Ok(t) = trap(js, p, rt::ATOM_APPLY) else { return Value::EXCEPTION };
        let Some(t) = t else { return js.call((*p).target, this, args) };
        for v in args {
            crate::object::incref_if_heap(*v);
        }
        let list = Value::object(crate::object::new_array(args.as_ptr(), args.len()) as *const Header);
        let r = js.call(t, (*p).handler, &[(*p).target, this, list]);
        decref(t);
        decref(list);
        r
    }
}
