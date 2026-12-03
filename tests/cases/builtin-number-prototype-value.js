// The prototypes of the primitive types are themselves wrappers of a value.
print(String(String.prototype) === "", String(Number.prototype), String(Boolean.prototype));
print(Number.prototype.toFixed(2), Boolean.prototype.valueOf(), String.prototype.length);
