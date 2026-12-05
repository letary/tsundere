// @engine: a thrown error's `stack` is its frames only in this engine (docs/interpreter.md, "Exceptions"), where V8's starts with `name: message`; console.log prints that line first, so the text is node's for the stacks node writes
// How console.log prints errors (crates/builtins/src/inspect.rs, `format_error`): a stack with
// frames as it is, after the error's `name: message` when the stack is frames only (this
// engine's); one without frames in brackets; indented where it is nested; its other keys after.
const framed = (e, frames) => {
  e.stack = frames
  return e
}
const t = framed(new TypeError("bad thing"), "    at thrower (app.js:9:22)\n    at app.js:10:7")
console.log(t)
console.log({ t })
console.log([t, 1])
// a stack that already starts with its line (V8's form) is printed as it is
console.log(framed(new Error("v8"), "Error: v8\n    at f (app.js:1:1)"))
// never thrown: no frames
console.log(new Error("never thrown"), new RangeError("r", { cause: { why: 1 } }))
class MyError extends Error {
  code = 7
}
console.log(framed(new MyError("mine"), "    at app.js:13:7"))
const named = framed(new MyError("named"), "    at app.js:14:1")
named.name = "MyError"
console.log(named)
console.log(new AggregateError([new Error("a")], "agg"))
