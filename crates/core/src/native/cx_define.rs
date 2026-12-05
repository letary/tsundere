//! `Cx`: property attributes (an own property's descriptor, a definition JS checks), every own
//! key, closing an object (`preventExtensions`, `seal`, `freeze`) and its tests, prototypes set
//! and objects made with one, and what `Reflect` adds (HasProperty, a read for a receiver,
//! construction, a delete that answers). The meanings are `descriptor.rs`'s, `closing.rs`'s and
//! the interpreter's; these are the doors to them. A proxy is its target here, with no trap
//! (`proxy.rs`), but for `has_property` and `get_with_receiver`, which are `in` and a read.

use super::{Cx, Descriptor, Handle, Integrity, Throw};
use crate::closing::{self, ProtoRefused};
use crate::descriptor;
use crate::property::refused;
use crate::string::convert;
use crate::value::Value;

impl Cx {
    /// [[GetOwnProperty]](o, key), `key` a property key (`to_property_key`'s): the property's
    /// whole descriptor, `None` when `o` has none of that name. On the value as it is: a string's
    /// units and `length` are its own, another primitive has none (ToObject is the builtin's
    /// step). A constructor's `prototype` is made, if it was not yet (`func.rs`).
    pub fn own_property(&mut self, o: &Handle, key: &Handle) -> Result<Option<Descriptor>, Throw> {
        let js = self.js();
        Ok(unsafe { descriptor::own_property(js, o.raw(), key.raw()) }?)
    }

    /// [[DefineOwnProperty]](o, key, desc) on an object, as ValidateAndApplyPropertyDescriptor
    /// checks it: whether it was defined; with `throw` a refusal is V8's TypeError instead
    /// (DefinePropertyOrThrow: "Cannot redefine property: x"). Panics when `o` is no object (the
    /// builtin's check, with its own message). What the VM cannot represent is a TypeError that
    /// says so (`error::unsupported`): an array's element given an accessor or other attributes,
    /// its `length` made read-only alone.
    pub fn define_property(&mut self, o: &Handle, key: &Handle, desc: &Descriptor, throw: bool) -> Result<bool, Throw> {
        assert!(o.is_object(), "define_property on a value that is no object");
        let js = self.js();
        match unsafe { descriptor::define_own(js, o.raw(), key.raw(), desc) }? {
            None => Ok(true),
            Some(_) if !throw => Ok(false),
            Some(why) => {
                let atom = convert::property_key(js, key.raw())?;
                let _ = refused(js, why, atom);
                Err(Throw::pending())
            }
        }
    }

    /// [[OwnPropertyKeys]](o): every own key of `o`, enumerable or not, the strings in JS's order
    /// (indices ascending, then the names as they were added) then the symbols; a string's
    /// indices and `length`; nothing for another primitive.
    pub fn own_property_keys(&mut self, o: &Handle) -> Vec<Handle> {
        unsafe { descriptor::own_property_keys(o.raw()) }.into_iter().map(Handle::from_raw).collect()
    }

    /// SetIntegrityLevel(o, level), and [[PreventExtensions]] for `Integrity::NoAdds`: no
    /// property can be added to `o` from now on, and (sealed) none deleted or reconfigured, and
    /// (frozen) no data property written. A primitive is left as it is. A typed array with
    /// elements cannot be sealed or frozen (V8's TypeError); an array is closed whole, its
    /// elements with it.
    pub fn close(&mut self, o: &Handle, level: Integrity) -> Result<(), Throw> {
        let js = self.js();
        unsafe { closing::close(js, o.raw(), level) }.map_err(|()| Throw::pending())
    }

    /// TestIntegrityLevel(o, level); for `Integrity::NoAdds`, whether `o` is not extensible. A
    /// primitive is closed to every level.
    pub fn is_closed(&mut self, o: &Handle, level: Integrity) -> bool {
        unsafe { closing::is_closed(o.raw(), level) }
    }

    /// [[SetPrototypeOf]](o, proto) on an object, `proto` an object or null: whether it was set
    /// (the same prototype is); with `throw` a refusal is V8's TypeError instead (`o` not
    /// extensible, a cycle, `Object.prototype`). Panics when `o` is no object or `proto` neither
    /// an object nor null (the builtin's checks, with their own messages).
    pub fn set_prototype_of(&mut self, o: &Handle, proto: &Handle, throw: bool) -> Result<bool, Throw> {
        assert!(o.is_object() && (proto.is_object() || proto.is_null()), "set_prototype_of on values of the wrong kinds");
        let Some(why) = (unsafe { closing::set_prototype(o.raw(), proto.raw()) }) else { return Ok(true) };
        if !throw {
            return Ok(false);
        }
        let msg = match why {
            ProtoRefused::NotExtensible => format!("{} is not extensible", self.object_tag(o)),
            ProtoRefused::Cycle => "Cyclic __proto__ value".to_string(),
            ProtoRefused::Immutable => "Immutable prototype object 'Object.prototype' cannot have their prototype set".to_string(),
        };
        Err(self.type_error(&msg))
    }

    /// OrdinaryObjectCreate(proto) (`Object.create`): a new plain object with no properties whose
    /// prototype is `proto`, an object or null (anything else is taken for null: the builtin
    /// checks first).
    pub fn object_with_prototype(&mut self, proto: &Handle) -> Handle {
        Handle::from_raw(unsafe { closing::object_with_prototype(proto.raw()) })
    }

    /// HasProperty(o, key) on an object (`key in o`, `Reflect.has`): an own property or one up the
    /// chain; a proxy's `has` trap. A TypeError when `o` is no object.
    pub fn has_property(&mut self, o: &Handle, key: &Handle) -> Result<bool, Throw> {
        let js = self.js();
        Self::result(unsafe { crate::interp::has_key(js, key.raw(), o.raw()) }).map(|b| b.to_boolean())
    }

    /// `o[key]` read for `receiver`, which a getter gets as `this` (`Reflect.get`); a proxy's
    /// `get` trap is given it. `key` is a property key.
    /// `o.[[Set]](key, v, receiver)` for a receiver other than `o` (OrdinarySet:
    /// `descriptor::set_with_receiver`): whether the write was done. `key` is a property key;
    /// a proxy along the way is its target.
    pub fn set_with_receiver(&mut self, o: &Handle, key: &Handle, v: &Handle, receiver: &Handle) -> Result<bool, Throw> {
        let js = self.js();
        unsafe { descriptor::set_with_receiver(js, o.raw(), key.raw(), v.raw(), receiver.raw()) }.map_err(|_| Throw::pending())
    }

    pub fn get_with_receiver(&mut self, o: &Handle, key: &Handle, receiver: &Handle) -> Result<Handle, Throw> {
        let js = self.js();
        Self::result(unsafe { crate::interp::get_with_receiver(js, o.raw(), key.raw(), receiver.raw()) })
    }

    /// [[Delete]](o, key) on an object, answering instead of throwing (`Reflect.deleteProperty`):
    /// false when `o` has the property and it is not configurable, true once it is gone (or never
    /// was). A proxy's `deleteProperty` trap decides for it.
    pub fn delete_property(&mut self, o: &Handle, key: &Handle) -> Result<bool, Throw> {
        // A typed array's element cannot be deleted (though it is described as configurable).
        if let Some(t) = unsafe { crate::typedarray::as_typed(o.raw()) }
            && let Some(Some(i)) = unsafe { crate::typedarray::numeric_key(key.raw()) }
            && i < unsafe { (*t).len }
        {
            return Ok(false);
        }
        if !unsafe { crate::proxy::is_proxy(o.raw()) }
            && let Some(d) = self.own_property(o, key)?
            && d.configurable == Some(false)
        {
            return Ok(false);
        }
        self.delete(o, key)?;
        Ok(true)
    }

    /// IsConstructor(v): a function `new` accepts (a class, an ordinary function, a builtin
    /// constructor, a function bound to one).
    pub fn is_constructor(&mut self, v: &Handle) -> bool {
        unsafe { crate::func::is_constructor(v.raw()) }
    }

    /// Construct(f, args, new_target) (`Reflect.construct`, `new f(...args)` whose new target is
    /// another constructor): the object the construction gives. A TypeError when either is not a
    /// constructor.
    pub fn construct(&mut self, f: &Handle, args: &[Handle], new_target: &Handle) -> Result<Handle, Throw> {
        for c in [f, new_target] {
            if !unsafe { crate::func::is_constructor(c.raw()) } {
                return Err(self.type_error(&format!("{} is not a constructor", crate::error::describe(c.raw()))));
            }
        }
        let raw = unsafe { core::slice::from_raw_parts(args.as_ptr() as *const Value, args.len()) };
        let js = self.js();
        Self::result(unsafe { crate::func::construct_at(js.vm, js.top, f.raw(), new_target.raw(), raw) })
    }
}
