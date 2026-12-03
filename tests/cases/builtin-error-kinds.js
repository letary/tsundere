// EvalError, URIError and AggregateError; the `cause` option of the error constructors; the
// constructors of the kinds inherit from Error.
const ae = new AggregateError([1, 2], "msg", { cause: 0 });
console.log(ae.name, ae.message, ae.errors.join(), ae.cause, Object.keys(ae).length, ae instanceof Error, AggregateError.length);
console.log(new Error("x", { cause: "c" }).cause, "cause" in new Error("x", {}), new TypeError("t", { cause: undefined }).hasOwnProperty("cause"));
console.log(Object.getPrototypeOf(TypeError) === Error, Object.getPrototypeOf(AggregateError) === Error, Object.getPrototypeOf(Error) === Function.prototype);
try { new AggregateError(5) } catch (e) { console.log(e.name) }
console.log(new EvalError("m").name, EvalError("x").message, EvalError.prototype.name, Object.getPrototypeOf(EvalError.prototype) === Error.prototype);
console.log(new URIError("u") instanceof URIError, String(new URIError("u")), URIError.length, URIError.name);
for (const E of [Error, TypeError, RangeError, ReferenceError, SyntaxError, EvalError, URIError, AggregateError]) {
  const d = Object.getOwnPropertyDescriptor(E.prototype, "message");
  console.log(E.name, E.prototype.constructor === E, E.prototype.message === "", d.enumerable, Object.prototype.toString.call(new E([])));
}
// The cause is read once, after the message, from an inherited property too; getters run.
const log = [];
const opts = Object.create({ get cause() { log.push("cause"); return "inherited"; } });
const e = new RangeError({ toString() { log.push("message"); return "m"; } }, opts);
console.log(e.cause, log.join(), Object.getOwnPropertyDescriptor(e, "cause").enumerable);
console.log("cause" in new Error("x", 5), "cause" in new Error("x", null), new Error(undefined, { cause: 1 }).hasOwnProperty("message"));
// AggregateError's errors come from any iterable, after the message.
const ae2 = new AggregateError(new Set(["a", "b"]).values(), undefined);
console.log(ae2.errors.join(), ae2.hasOwnProperty("message"), Object.getOwnPropertyDescriptor(ae2, "errors").enumerable, Array.isArray(ae2.errors));
class MyAgg extends AggregateError {}
const ma = new MyAgg([], "x");
console.log(ma instanceof MyAgg, ma instanceof AggregateError, ma.name, ma.errors.length);
try { AggregateError(undefined) } catch (err) { console.log(err.name) }
console.log("errors" in AggregateError.prototype, AggregateError.prototype.name);
