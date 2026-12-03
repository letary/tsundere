// Every object inherits from Object.prototype: instanceof Object holds for literals, arrays,
// functions, class instances and errors, instanceof Array for arrays only; the prototypes of the
// builtin classes chain as in JS.
class A {}
class B extends A {}
const fn = function () {};
const values = [{}, [], fn, () => 1, new A(), new B(), new Error("e"), A, Math, JSON];
print(values.map((v) => v instanceof Object).join());
print(values.map((v) => v instanceof Array).join());
print([1, "s", true, null, undefined].map((v) => v instanceof Object).join());
print(Object.getPrototypeOf([]) === Array.prototype, Object.getPrototypeOf(Array.prototype) === Object.prototype);
print(Object.getPrototypeOf(new B()) === B.prototype, Object.getPrototypeOf(B) === A, Object.getPrototypeOf(B.prototype) === A.prototype);
print(Object.getPrototypeOf(A.prototype) === Object.prototype, Object.getPrototypeOf(Object.prototype), Object.getPrototypeOf(1) === Number.prototype);
print(Object.getPrototypeOf(new TypeError("t")) === TypeError.prototype, Object.getPrototypeOf(TypeError.prototype) === Error.prototype);
print(Object.getPrototypeOf(fn) === Object.getPrototypeOf(A), Object.getPrototypeOf(Object.getPrototypeOf(fn)) === Object.prototype);
print([].constructor === Array, ({}).constructor === Object, new B().constructor === B, "x".constructor === String, (1).constructor === Number);
print(Object.prototype.hasOwnProperty.call([], "length"), [].hasOwnProperty("0"), [1].propertyIsEnumerable("0"), [1].propertyIsEnumerable("length"));
print(Object.prototype.isPrototypeOf([]), Array.prototype.isPrototypeOf([]), A.prototype.isPrototypeOf(new B()), B.prototype.isPrototypeOf(new A()));
print(Object.prototype.isPrototypeOf(1), Object.prototype.isPrototypeOf(Object.prototype), A.isPrototypeOf(B), Error.prototype.isPrototypeOf(new RangeError()));
print(new B().propertyIsEnumerable("constructor"), B.prototype.propertyIsEnumerable("constructor"), "ab".propertyIsEnumerable(1), "ab".propertyIsEnumerable("length"));
// instanceof of a non-callable without a [Symbol.hasInstance] is a TypeError (the method:
// class-symbol-hasinstance.js).
try {
  print({} instanceof {});
} catch (e) {
  print(e.name);
}
// An ordinary function's prototype inherits from Object.prototype; with a prototype that is not
// an object, `new` gives an instance of Object.prototype; `extends null` inherits from nothing.
function F() {}
print(Object.getPrototypeOf(F.prototype) === Object.prototype, new F() instanceof Object, `${new F()}`);
F.prototype = 1;
print(Object.getPrototypeOf(new F()) === Object.prototype, new F().hasOwnProperty("x"));
class N extends null {}
print(Object.getPrototypeOf(N.prototype), "toString" in N.prototype);
// Function.prototype is itself a function (not a constructor) that returns undefined.
const FP = Object.getPrototypeOf(fn);
print(typeof FP, FP(), FP.length, JSON.stringify(FP.name), Object.prototype.toString.call(FP), FP instanceof Object);
print(Object.getPrototypeOf(FP) === Object.prototype, FP.call === fn.call, Object.keys(FP).length, FP.hasOwnProperty("bind"));
try {
  new FP();
} catch (e) {
  print(e.name);
}
