//! `WeakRef`: an object that holds another without keeping it alive (`Cx::weak`). `deref()` is
//! the target while something else holds it, undefined after. The engine counts references, so
//! the target goes the moment its last strong reference does: it is not kept until the end of
//! the job as JS keeps it. Only an object can be a target (JS allows unregistered symbols too).

use tsundere_core::native::{Args, Class, Cx, Handle, Table, Throw, Weak};

pub static WEAK_REF: Class = Class {
    name: "WeakRef",
    constructor: weak_ref,
    length: 1,
    prototype: &PROTOTYPE,
    statics: &Table::EMPTY,
    extends: None,
    intrinsic: None,
};

const PROTOTYPE: Table = Table { methods: &[("deref", deref, 0)], strings: &[("@@toStringTag", "WeakRef")], ..Table::EMPTY };

/// `new WeakRef(target)`.
pub fn weak_ref(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor WeakRef requires 'new'"));
    }
    match cx.weak(args.get(0)) {
        Some(w) => Ok(cx.new_instance_with(&WEAK_REF, w)),
        None => Err(cx.type_error("WeakRef: target must be an object")),
    }
}

/// `deref()`: the target, or undefined once it is gone.
pub fn deref(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    // The target is taken out as a count on it, not as a borrow of the data.
    let Some(target) = cx.with_data(this, |w: &mut Weak| w.get()) else {
        return Err(cx.type_error(&format!("Method WeakRef.prototype.deref called on incompatible receiver {}", this.describe())));
    };
    Ok(target.unwrap_or(Handle::undefined()))
}
