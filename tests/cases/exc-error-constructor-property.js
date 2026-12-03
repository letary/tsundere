// An error reaches its constructor through its prototype.
print(new TypeError("x").constructor === TypeError, new Error().constructor === Error);
print(TypeError.prototype.constructor === TypeError);
