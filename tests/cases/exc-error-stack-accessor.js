// @engine: Error.prototype.stack is an accessor (the error-stack-accessor proposal, as test262 has it); V8 gives every error an own `stack` with its frames. This engine keeps no positions: an error's stack is its `name: message`
const e = new TypeError("bad");
const d = Object.getOwnPropertyDescriptor(Error.prototype, "stack");
print(typeof d.get, typeof d.set, d.enumerable, d.configurable, Object.hasOwn(e, "stack"));
print(e.stack, d.get.call(new RangeError("r")), d.get.call({}));
e.stack = "replaced";
print(e.stack, Object.hasOwn(e, "stack"), Object.getOwnPropertyDescriptor(e, "stack").enumerable);
e.stack = "again";
print(e.stack);
for (const [what, f] of [
  ["a number receiver", () => d.get.call(1)],
  ["a non-string value", () => d.set.call(new Error(), 5)],
  ["no value", () => d.set.call(new Error())],
  ["Error.prototype itself", () => d.set.call(Error.prototype, "x")],
]) {
  try {
    f();
    print(what, "no error");
  } catch (err) {
    print(what, err.constructor.name);
  }
}
const plain = {};
d.set.call(plain, "on a plain object");
print(plain.stack);
