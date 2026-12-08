// `for (const [a, b] of x)` of two plain names is one instruction (`IterNextPair`,
// interp/iter.rs): the step and what `[a, b]` binds from its value, with no pair array made for a
// map's or a set's entries and an array of two or more read where it is. Every other value is
// taken apart as the pattern's own code does, so this case runs the qualifying heads against the
// shapes that keep the pattern's code, over every kind of step value: a value that is no array,
// one too short or with holes, a string, a set, an object with its own iterator, an array whose
// `[Symbol.iterator]` the program replaced, one that is not iterable (a TypeError, which closes
// the outer iterator); the map changed during the walk; leaving the loop; a generator and an async
// function holding it across a suspension.
const show = (v) => (typeof v === "symbol" ? v.toString() : Array.isArray(v) ? "[" + v.map(show).join(",") + "]" : String(v));
const pairs = (x) => {
  const out = [];
  for (const [a, b] of x) out.push(show(a) + ":" + show(b));
  return out.join(" ");
};
const lets = (x) => {
  const out = [];
  for (let [a, b] of x) {
    out.push(show(a) + ":" + show(b));
    a = "changed";
  }
  return out.join(" ");
};
const m = new Map([["a", 1], [2, { two: 2 }], [NaN, undefined]]);

// The qualifying heads over the values that take the fast paths.
print("map", pairs(m), "|", lets(m));
print("entries()", pairs(m.entries()), "|", pairs(new Set([1, "x"]).entries()));
print("arrays", pairs([[1, 2], [3, 4, 5], ["x", "y"]]), "|", pairs(Object.entries({ p: 1, q: [2] })), "|", pairs(["a", "b"].entries()));
print("values()", pairs(new Map([[1, [10, 20]], [2, [30, 40]]]).values()));

// Values the pattern's own code takes apart.
print("short", pairs([[], [1], [1, 2]]));
print("holes", pairs([[, 2], [1, ,], [, ,], [, , 3]]));
print("strings", pairs(["ab", "a", "", "\u{1F600}x", "xyz"]));
print("sets", pairs([new Set([1, 2]), new Set([3]), new Map([[4, 5]])]));
function* three() {
  try {
    yield 1;
    yield 2;
    yield 3;
  } finally {
    print("  inner generator closed");
  }
}
print("generator values", pairs([three()]));
const counted = {
  [Symbol.iterator]() {
    let i = 0;
    return {
      next: () => ({ value: "v" + i++, done: i > 5 }),
      return: () => {
        print("  inner iterator closed after", i);
        return {};
      },
    };
  },
};
print("own iterator", pairs([counted]));
const re = /(\w)(\w)/.exec("xy");
const sub = new (class extends Array {})(7, 8);
const frozen = Object.freeze([9, 10]);
const named = Object.assign([11, 12], { extra: 1 });
print("other arrays", pairs([re, sub, frozen, named, Array.from("pq")]));

// Not iterable: a TypeError at the value, and the outer iterator is closed.
function* outer(values) {
  try {
    yield* values;
  } finally {
    print("  outer closed");
  }
}
for (const bad of [undefined, null, 5, {}, Symbol("s")]) {
  const seen = [];
  try {
    for (const [a, b] of outer([[1, 2], bad, [3, 4]])) seen.push(a + b);
  } catch (e) {
    seen.push(e.constructor.name);
  }
  print("not iterable", show(bad), seen.join(","));
}

// A `[Symbol.iterator]` the program put on Array.prototype is what takes each pair apart, a map's
// too; put back, the fast paths again.
const arrayIterator = Array.prototype[Symbol.iterator];
// Made before: a constructor iterates its array.
const one = new Map([[1, 2]]);
const setOfString = new Set(["s"]);
const setOfArray = new Set([[1, 2, 3]]);
Array.prototype[Symbol.iterator] = function* () {
  yield "first of " + this.length;
  yield "second";
};
const replaced = [];
for (const [a, b] of m) replaced.push(a + "/" + b);
for (const [a, b] of one.entries()) replaced.push(a + "/" + b);
for (const [a, b] of setOfString.entries()) replaced.push(a + "/" + b);
for (const [a, b] of setOfArray) replaced.push(a + "/" + b);
print("replaced", replaced.join(" "));
Array.prototype[Symbol.iterator] = arrayIterator;
print("put back", pairs(m), pairs([[1, 2]]));
// Replaced and an own `[Symbol.iterator]` on one array.
const ownIter = [1, 2];
ownIter[Symbol.iterator] = function* () {
  yield "own";
};
print("own on one", pairs([ownIter, [3, 4]]));

// The shapes that keep the pattern's code, over the same map: defaults, a hole, a rest, a nested
// pattern, one name, three names, `var`, assignment targets, names a closure captures.
const out = [];
for (const [a, b = "default"] of [[1], [2, 3]]) out.push(a + "=" + b);
for (const [, b] of m) out.push("hole " + show(b));
for (const [a, ...rest] of [[1, 2, 3]]) out.push(a + " rest " + rest.join("+"));
for (const [[a, b], c] of [[[1, 2], 3]]) out.push("nested " + a + b + c);
for (const [a] of m) out.push("one " + a);
for (const [a, b, c] of [[1, 2, 3]]) out.push("three " + a + b + c);
for (var [va, vb] of m) out.push("var " + va);
let x, y;
for ([x, y] of m) out.push("assign " + x);
const o = {};
for ([o.k, o["v"]] of m) out.push("members " + o.k);
const fns = [];
for (const [k, v] of m) fns.push(() => k + ":" + show(v));
print(out.join(", "));
print("after", va, show(vb), x, show(y), o.k, show(o.v), fns.map((f) => f()).join(" "));

// The map changed during the walk; leaving it.
let walk = new Map([[1, "a"], [2, "b"], [3, "c"]]);
const seen = [];
for (const [k, v] of walk) {
  seen.push(k + v);
  if (k === 1) walk.set(4, "d");
  if (k === 2) walk.delete(3);
  if (k === 4) walk.clear();
}
print("changed", seen.join(), walk.size);
const firstOf = (map) => {
  for (const [k, v] of map) if (v === "y") return k;
  return "none";
};
seen.length = 0;
for (const [k, v] of new Map([[1, "x"], [2, "y"]])) {
  seen.push(k);
  break;
}
try {
  for (const [k, v] of new Map([[1, "x"], [2, "y"]])) {
    seen.push(k);
    if (v === "y") throw new Error("thrown at " + k);
  }
} catch (e) {
  seen.push(e.message);
}
print("left", seen.join(), firstOf(new Map([[1, "x"], [2, "y"]])), firstOf(new Map()));
// `return` on the map iterators' prototype: called when the walk is left early.
const mapIterProto = Object.getPrototypeOf(new Map().entries());
mapIterProto.return = function () {
  print("  map iterator return");
  return {};
};
for (const [k, v] of new Map([[1, 2], [3, 4]])) break;
for (const [k, v] of new Map([[1, 2]])) {
}
try {
  for (const [k, v] of outer([])) {
  }
  for (const [k, v] of new Map([[1, 2], [3, undefined]])) if (v === undefined) throw new Error("x");
} catch (e) {}
delete mapIterProto.return;

// A generator and an async function holding the walk.
function* walker(map) {
  for (const [k, v] of map) yield k + "=" + v;
}
walk = new Map([["a", 1], ["b", 2], ["c", 3]]);
const g = walker(walk);
const got = [g.next().value];
walk.set("d", 4);
walk.delete("b");
for (const s of g) got.push(s);
print("generator", got.join());
async function slow(map) {
  const parts = [];
  for (const [k, v] of map) {
    parts.push(k + v);
    await null;
    if (k === "a") map.set("z", 26);
  }
  return parts.join();
}
slow(new Map([["a", 1], ["b", 2]])).then((v) => print("async", v));
