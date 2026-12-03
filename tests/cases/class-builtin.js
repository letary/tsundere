// Classes that extend the builtin error classes: the instance is made by the native constructor
// with the subclass's prototype; `instanceof` across builtin and user classes; ToString through
// Error.prototype.toString with a `name` the subclass defines.
class AppError extends Error {
  constructor(message, code) {
    super(message);
    this.code = code;
  }
  get name() {
    return "AppError";
  }
  describe() {
    return `${this.name} #${this.code}: ${this.message}`;
  }
}
class NotFound extends AppError {
  constructor(what) {
    super(what + " not found", 404);
  }
}
const e = new NotFound("page");
print(e.describe(), "" + e, e.message, e.code);
print(e instanceof NotFound, e instanceof AppError, e instanceof Error, e instanceof TypeError);
const te = new TypeError("t");
print(te instanceof AppError, te instanceof Error);

// thrown and caught like any error
try {
  throw new NotFound("file");
} catch (x) {
  print(x instanceof AppError, x.message, `${x}`);
}

// an implicit constructor forwards the message; the class's name field overrides the kind's
class Simple extends RangeError {}
class WithName extends Error {
  name = "WithName";
}
const s = new Simple("range");
const w = new WithName("named");
print(s.message, s instanceof RangeError, s instanceof Simple, "" + s, "" + w);
