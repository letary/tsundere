// instanceof consults the right-hand side's [Symbol.hasInstance] first (called with the left-hand
// side, its result made a boolean), which lets an object that is no function stand there; without
// one it is the ordinary check, which Function.prototype[Symbol.hasInstance] also is.
function check(f) {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const FP = Object.getPrototypeOf(function () {});
class Even {
  static [Symbol.hasInstance](n) {
    return n % 2 === 0;
  }
}
print(2 instanceof Even, 3 instanceof Even, new Even() instanceof Even, "4" instanceof Even);
const calls = [];
const Duck = {
  [Symbol.hasInstance](v) {
    calls.push(this === Duck, typeof v);
    return v && typeof v.quack === "function" ? 1 : "";
  },
};
print({ quack() {} } instanceof Duck, {} instanceof Duck, null instanceof Duck, calls.join());
// Inherited by a subclass; a plain class still checks its chain.
class Base {
  static [Symbol.hasInstance](v) {
    return v === "base";
  }
}
class Derived extends Base {}
class Plain {}
print("base" instanceof Derived, new Derived() instanceof Derived, new Plain() instanceof Plain, [] instanceof Array, [] instanceof Object);
// Function.prototype[Symbol.hasInstance] is the ordinary check, callable directly.
const hasInstance = FP[Symbol.hasInstance];
print(hasInstance.call(Plain, new Plain()), hasInstance.call(Plain, {}), hasInstance.call(Array, []), hasInstance.call({}, {}), hasInstance.call(Array));
print(hasInstance.call(Base, "base"), Base[Symbol.hasInstance] === hasInstance, Plain[Symbol.hasInstance] === hasInstance);
const bound = Plain.bind(null);
print(new Plain() instanceof bound, hasInstance.call(bound, new Plain()), {} instanceof bound, "base" instanceof Base.bind(null));
// Undefined or null there is no method: the ordinary check, which needs a function.
print(check(() => ({}) instanceof { [Symbol.hasInstance]: undefined }), check(() => 1 instanceof { [Symbol.hasInstance]: null }));
function F() {}
print(check(() => {
  F[Symbol.hasInstance] = undefined;
}).split(":")[0], Object.hasOwn(F, Symbol.hasInstance));
print(new F() instanceof F, check(() => new F() instanceof Object.assign(function G() {}, { [Symbol.hasInstance]: null })).split(":")[0]);
// Errors: a method that cannot be called, one that throws, a right-hand side that is no object.
print(check(() => 1 instanceof { [Symbol.hasInstance]: 1 }), check(() => 1 instanceof { [Symbol.hasInstance]: {} }), check(() => 1 instanceof { [Symbol.hasInstance]: "s" }));
print(check(() => 1 instanceof { [Symbol.hasInstance]() { throw new RangeError("no"); } }), check(() => 1 instanceof 5), check(() => 1 instanceof {}));
print(check(() => ({}) instanceof { [Symbol.hasInstance]: Symbol("x") }), check(() => 1 instanceof { [Symbol.hasInstance]: [] }));
// Function.prototype's method is read-only.
print(check(() => {
  FP[Symbol.hasInstance] = () => true;
}), [] instanceof Plain, Object.prototype.propertyIsEnumerable.call(FP, Symbol.hasInstance));
// A getter for the method runs on each instanceof.
let gets = 0;
const Counted = {
  get [Symbol.hasInstance]() {
    gets++;
    return () => true;
  },
};
print(1 instanceof Counted, 2 instanceof Counted, gets);
// Errors keep their kind: instanceof against the error constructors is unchanged.
print(new TypeError("t") instanceof Error, new RangeError("r") instanceof TypeError, check(() => null.x) instanceof Object);
