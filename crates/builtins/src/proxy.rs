//! `Proxy`: the constructor and `Proxy.revocable`. What a proxy does is the VM's (`tsundere_core`'s
//! `proxy.rs`, which lists the traps it calls and the ones it does not).

use tsundere_core::native::{Args, Class, Cx, Descriptor, Handle, Table, Throw};

pub static PROXY: Class = Class {
    name: "Proxy",
    constructor: proxy,
    length: 2,
    prototype: &Table::EMPTY,
    statics: &Table { methods: &[("revocable", revocable, 2)], ..Table::EMPTY },
    extends: None,
    intrinsic: None,
};

/// `new Proxy(target, handler)`.
pub fn proxy(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    if !cx.is_construct() {
        return Err(cx.type_error("Constructor Proxy requires 'new'"));
    }
    make(cx, args)
}

fn make(cx: &mut Cx, args: Args) -> Result<Handle, Throw> {
    match cx.proxy(args.get(0), args.get(1)) {
        Some(p) => Ok(p),
        None => Err(cx.type_error("Cannot create proxy with a non-object as target or handler")),
    }
}

/// `Proxy.revocable(target, handler)`: `{ proxy, revoke }`, where `revoke()` revokes the proxy.
/// The function is `revoke_this` bound to the proxy, named "" as JS's is; a second call finds
/// the proxy revoked already and does nothing.
pub fn revocable(cx: &mut Cx, _this: &Handle, args: Args) -> Result<Handle, Throw> {
    let p = make(cx, args)?;
    let f = cx.function("", revoke_this, 0);
    let revoke = cx.bind(&f, &p, &[])?;
    let name = cx.string("name")?;
    let empty = cx.string("")?;
    let desc = Descriptor { value: Some(empty), writable: Some(false), enumerable: Some(false), configurable: Some(true), ..Descriptor::default() };
    cx.define_property(&revoke, &name, &desc, true)?;
    let o = cx.object();
    cx.set(&o, "proxy", &p)?;
    cx.set(&o, "revoke", &revoke)?;
    Ok(o)
}

/// The revocation function's target: revokes `this`, the proxy it was bound to.
fn revoke_this(cx: &mut Cx, this: &Handle, _args: Args) -> Result<Handle, Throw> {
    cx.revoke_proxy(this);
    Ok(Handle::undefined())
}
