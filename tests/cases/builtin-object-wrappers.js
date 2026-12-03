// Object(primitive) makes a wrapper object: typeof is "object", its value is the primitive.
const n = Object(1);
print(typeof n, n + 1, typeof Object("s"), Object("s").length, typeof Object(true));
print(typeof Object.assign(5, { a: 1 }), Object.assign("ab").length);
const valueOf = Object.prototype.valueOf;
const box = { v: valueOf };
print(typeof box.v());
