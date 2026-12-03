// @skip: Array.prototype is a plain object in the VM, not an empty array as in JS: Array.isArray(Array.prototype) is false, its length undefined, JSON.stringify of it "{}", and concat treats it as one element, all executors
// Array.prototype is itself an (empty) array, and points back at Array.
print(Array.isArray(Array.prototype), Array.prototype.length, JSON.stringify(Array.prototype));
print(Array.prototype.constructor === Array, [].constructor === Array, Object.prototype.constructor === Object);
print(Array.prototype.concat(1).length);
