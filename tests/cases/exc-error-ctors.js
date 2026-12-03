// The Error constructors, with and without new: the message (ToString of the argument, none of
// its own when undefined), the name from the prototype, ToString as `name: message`, the
// prototype chain; changing name and message afterwards.
const kinds = [Error, TypeError, RangeError, ReferenceError, SyntaxError];
for (let i = 0; i < kinds.length; i++) {
  const K = kinds[i];
  const a = new K("msg " + i);
  const b = K("called");
  const c = new K();
  print(a.name, a.message, b.message, c.message === "", a instanceof K, b instanceof K, a instanceof Error, "" + a, "" + c);
}
print(new Error(42).message, new Error(true).message, new Error(null).message, new Error(undefined).message === "");
print(new Error([1, 2]).message, new Error({}).message, new Error("").message === "", new Error(-0).message);
print(Error.prototype.name, TypeError.prototype.name, RangeError.prototype.name, Error.prototype.message === "");
print(typeof Error.prototype, TypeError.prototype instanceof Error, Error.prototype instanceof Error);
print(new TypeError("t") instanceof RangeError, new Error("e") instanceof TypeError, typeof Error, typeof new Error());
print(TypeError.prototype === TypeError.prototype, TypeError.prototype === RangeError.prototype);
const e = new Error("first");
e.message = "second";
print(e, e.message);
const f = new RangeError();
f.message = "added";
print(f);
const g = new Error("named");
g.name = "Custom";
print(g, "" + g);
const h = new Error("");
h.name = "";
print("[" + h + "]");
const h2 = new Error("only message");
h2.name = "";
print(h2);
const h3 = new TypeError("undefined name");
h3.name = undefined;
print(h3);
print([new Error("a"), new TypeError("b")], `${new SyntaxError("c")}`);
const withData = new TypeError("data");
withData.code = 42;
print(withData.code, withData.message, withData.name);
// an object that merely looks like an error is not one
print({ name: "Error", message: "m" });
// a thrown constructed error is caught as any value
try {
  throw new ReferenceError("thrown");
} catch (err) {
  print(err instanceof ReferenceError, err instanceof Error, err.name, err.message);
}
// a changed prototype name shows in every error of that kind
SyntaxError.prototype.name = "Renamed";
print(new SyntaxError("x"), new SyntaxError("y").name);
