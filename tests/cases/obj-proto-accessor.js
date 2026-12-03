// @skip: unsupported: Object.prototype has no `__proto__` accessor (one there would keep every add to a plain object from being cached), so reading or assigning an inherited `__proto__`, or `"__proto__" in o`, ends the program: fatal "`__proto__` (Object.prototype's accessor) is not supported yet", all executors. An own `__proto__` (JSON.parse, a computed key) is an ordinary property (builtin-json-reviver-delete).
// `__proto__` reads and sets the prototype through Object.prototype's accessor.
class A {}
const a = new A();
print(a.__proto__ === A.prototype, ({}).__proto__ === Object.prototype, "__proto__" in a);
const b = {};
b.__proto__ = A.prototype;
print(b instanceof A, Object.keys(b).length);
