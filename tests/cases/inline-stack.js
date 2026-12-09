// @env: TSUN_INLINE_OWN=1
// @engine: an inlined body is no frame (docs/language.md, "Inlined calls"): an error it raises lists its caller at the statement of the call, where node lists the method's frame too
// What an error's stack shows when it is raised in an inlined body: the frames of its callers,
// the innermost at the call's statement; a method called where it is not inlined has its frame.
class Q {
  boom(x) {
    if (x) throw new Error("boom");
    return 1;
  }
}
const frames = (e) =>
  String(e.stack)
    .split("\n")
    .map((l) => l.trim().replace(/\(.*[\\/]/, "(").replace(/^at .*[\\/]/, "at "))
    .join(" | ");
function caller(q) {
  const r = q.boom(1);
  return r;
}
try {
  caller(new Q());
} catch (e) {
  print(frames(e));
}
const call = (q, m) => q[m](1);
try {
  call(new Q(), "boom");
} catch (e) {
  print(frames(e));
}
