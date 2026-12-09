// @skip(inline): an inlined body is no frame: its error's stack lists its caller at the call (docs/language.md, "Inlined calls")
// An error's `stack`: the frames its throw unwound, innermost first, a line each. node's text differs (a first line with the message, its own
// frames below ours), so the lines are compared as `name line` (V8 also names a method by its class, `K.run`).
function inner(x) {
  if (x > 1) {
    throw new RangeError("too big");
  }
  return x;
}
function middle(x) {
  const y = inner(x);
  return y + 1;
}
class K {
  run(x) {
    return middle(x) * 2;
  }
}
const frames = (e) =>
  String(e.stack)
    .split("\n")
    .filter((l) => l.includes("exc-stack.js"))
    .map((l) => l.trim().replace(/\(?[^ (]*exc-stack\.js:/, "").replace(")", "").replace(/^at (\w+\.)?/, "").replace(/:\d+$/, ""));
try {
  new K().run(5);
} catch (e) {
  console.log(frames(e).slice(0, 3).join(" | "));
  console.log(Object.keys(e).includes("stack"), typeof e.stack, e.message);
}
// The same error thrown again keeps its first stack; a value that is no error gets none.
let first;
try {
  try {
    inner(9);
  } catch (e) {
    first = e.stack;
    throw e;
  }
} catch (e) {
  console.log(e.stack === first);
}
try {
  throw { plain: true };
} catch (e) {
  console.log(e.stack);
}
// An engine's own TypeError has one too.
function bad(o) {
  return o.missing.deeper;
}
try {
  bad({});
} catch (e) {
  console.log(e instanceof TypeError, frames(e)[0]);
}
