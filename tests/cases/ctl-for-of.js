// for..of over arrays and strings: a binding per iteration that closures keep, break / continue /
// return (also through finally), strings by code point (surrogate pairs, a lone surrogate), an
// array that grows or shrinks while it is iterated (the iterator reads the length each step), an
// existing variable, a member and a var as the head, nested loops, an empty array, the iterable
// evaluated once, and the errors for values that are not iterable.
const fs = [];
for (const x of [10, 20, 30]) fs.push(() => x);
print(fs.map((f) => f()).join());
const gs = [];
for (let x of [1, 2, 3]) {
  x *= 2;
  gs.push(() => x);
}
print(gs.map((f) => f()).join());
let s = "";
for (const v of [1, 2, 3, 4, 5, 6]) {
  if (v === 2) continue;
  if (v === 5) break;
  s += v;
}
print(s);
function find(xs, want) {
  for (const x of xs) {
    if (x === want) return "found " + x;
  }
  return "missing";
}
print(find([1, 2, 3], 2), find([], 1), find([4], 5));
for (const ch of "a💩b") print(ch, ch.length);
const lone = "x\uD800y";
let units = "";
for (const ch of lone) units += ch.length;
print(units);
// The array is read at each step: pushing extends the loop, popping ends it early.
const grow = [1, 2, 3];
let seen = "";
for (const v of grow) {
  seen += v;
  if (v < 3) grow.push(v + 10);
}
print(seen);
const shrink = [1, 2, 3, 4];
seen = "";
for (const v of shrink) {
  seen += v;
  shrink.pop();
}
print(seen);
// Other heads: an outer let, a member, a var.
let last;
for (last of ["p", "q"]) {
}
print(last);
const box = { v: 0 };
for (box.v of [7, 8]) {
}
print(box.v);
function withVar() {
  for (var w of [1, 2, 3]) {
  }
  return w;
}
print(withVar());
// Nested, and the iterable is evaluated once.
let count = 0;
function make() {
  count++;
  return [1, 2];
}
let pairs = "";
for (const a of make()) {
  for (const b of "xy") pairs += a + b + " ";
}
print(pairs.slice(0, pairs.length - 1), count);
for (const nothing of []) print("never", nothing);
// break and return through finally.
let log = "";
function early() {
  for (const v of [1, 2, 3]) {
    try {
      if (v === 2) return "r" + v;
    } finally {
      log += "f" + v;
    }
  }
  return "end";
}
print(early(), log);
// The head's name is in its dead zone while the iterable is evaluated.
try {
  for (const tdz of [tdz]) print("never");
} catch (e) {
  print(e.name);
}
// Values that are not iterable.
for (const bad of [undefined, null, 5, true]) {
  try {
    for (const x of bad) print("never", x);
  } catch (e) {
    print(e instanceof TypeError);
  }
}
