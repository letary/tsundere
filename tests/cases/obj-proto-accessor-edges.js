// `__proto__` where JS has Object.prototype's accessor: the getter for any receiver that inherits
// from Object.prototype (a primitive's is its prototype), the setter's refusals (a cycle, an
// object that is not extensible, Object.prototype itself) and what it ignores (a value that is
// no object, a primitive receiver); an object with no Object.prototype on its chain has an
// ordinary property of that name.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
print((1).__proto__ === Number.prototype, "ab".__proto__ === String.prototype, [].__proto__ === Array.prototype, (() => 1).__proto__ === Function.prototype);
print(Object.prototype.__proto__, Object.getPrototypeOf(Object.create(Array.prototype).__proto__) === Object.prototype);
const n = Object.create(null);
print(n.__proto__, "__proto__" in n, t(() => (n.__proto__ = 1)), n.__proto__, Object.keys(n).join());
const o = {};
o.__proto__ = 5;
print(Object.getPrototypeOf(o) === Object.prototype, Object.keys(o).length);
o.__proto__ = null;
print(Object.getPrototypeOf(o), o.__proto__, "__proto__" in o);
const a = {};
const b = Object.create(a);
print(t(() => (a.__proto__ = b)), Object.getPrototypeOf(a) === Object.prototype);
const frozen = Object.preventExtensions({});
print(t(() => (frozen.__proto__ = {})), t(() => (frozen.__proto__ = Object.prototype)));
print(t(() => (Object.prototype.__proto__ = {})), t(() => (Object.prototype.__proto__ = null)));
print(t(() => ((1).__proto__ = {})), (1).__proto__ === Number.prototype);
// An own `__proto__` shadows the accessor; reads through `in`, a getter's receiver, a class.
const own = JSON.parse('{"__proto__": 7}');
print(own.__proto__, Object.getPrototypeOf(own) === Object.prototype);
class A {}
class B extends A {}
const x = new B();
print(x.__proto__ === B.prototype, x.__proto__.__proto__ === A.prototype, Reflect.get(Object.prototype, "__proto__", x) === B.prototype);
x.__proto__ = A.prototype;
print(x instanceof B, x instanceof A);
