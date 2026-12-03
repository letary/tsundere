// @error: Duplicate __proto__ fields are not allowed in object literals
// Two `__proto__: v` in one literal are an early error (a computed one would not count).
const o = { __proto__: null, a: 1, "__proto__": {} };
