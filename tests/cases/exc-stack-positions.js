// @engine: the text of a stack is this engine's (`at name (file:line:column)`, the column in bytes, no message line), not V8's.
// @skip(inline): an inlined body is no frame: its error's stack lists its caller at the call (docs/language.md, "Inlined calls")
// An error's stack in full, every frame's line and column, the file named without its folder: the same from the text and from the tree a
// bundler hands over (the `tree` executor), and from a file. Statements on one line, a method, an arrow, a getter, a constructor, a callback of a
// builtin, an anonymous function, a statement that starts the script.
const frames = (e) =>
  String(e.stack)
    .split("\n")
    .map((l) => l.trim().replace(/\(.*[\\/]/, "(").replace(/^at .*[\\/]/, "at "));
class Box {
  constructor(v) {
    if (v < 0) throw new RangeError("negative");
    this.v = v;
  }
  get twice() { return this.check() * 2; }
  check() { if (this.v > 9) { null.x; } return this.v; }
}
const make = (v) => new Box(v);
function viaMap(list) { return list.map((v) => make(v).twice); }
try { viaMap([1, 2, 10]); } catch (e) { print(frames(e).join("\n")); }
try { make(-1); } catch (e) { print(frames(e).join("\n")); }
try {
  (function () {
    let a = 1; let b = 2; throw new Error("on one line " + (a + b));
  })();
} catch (e) {
  print(frames(e).join("\n"));
}
// What a minifier makes of statements (a comma's parts, the branch of a `&&`): each has its place.
function first() { return 1; }
function joined(x) { return first(), x && (first(), x.y.z), first(); }
try { joined({}); } catch (e) { print(frames(e).slice(0, 2).join("\n")); }
