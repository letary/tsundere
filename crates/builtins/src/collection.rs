//! Steps the collections share (`Map`, `Set`, `WeakMap`, `WeakSet`). The table a `Map` or a `Set`
//! keeps its entries in, and the native data of both and of their iterators, are the VM's
//! (`tsundere_core::native::collection`): the interpreter reads them where a call of `get` or
//! `has`, or a step of an iterator, would.

use crate::message_text;
use tsundere_core::native::{Cx, Handle, Throw};

pub(crate) use tsundere_core::native::collection::{Table, canonical};

/// The TypeError of a method called on something that is not its kind of object (V8's message:
/// "Method Map.prototype.get called on incompatible receiver #<Object>").
pub(crate) fn incompatible(cx: &mut Cx, method: &str, this: &Handle) -> Throw {
    match message_text(cx, this) {
        Ok(text) => cx.type_error(&format!("Method {method} called on incompatible receiver {text}")),
        Err(t) => t,
    }
}

/// What a constructor given an iterable adds through: the new collection's `name` property (its
/// `set` or `add`, which a subclass can override), a TypeError unless it is callable.
pub(crate) fn adder(cx: &mut Cx, o: &Handle, name: &str, class: &str) -> Result<Handle, Throw> {
    let f = cx.get(o, name)?;
    if f.is_callable() {
        return Ok(f);
    }
    let text = message_text(cx, &f)?;
    Err(cx.type_error(&format!("'{text}' returned for property '{name}' of object '#<{class}>' is not a function")))
}
