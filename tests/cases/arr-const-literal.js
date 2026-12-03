// An array literal of constants is one instruction (`NewArrK`) that copies the literal's values
// into a new array each time it runs: an array of its own, the same as one built element by
// element, whatever is done to it.
function make() { return [1, 2.5, -0, 1e400, -1e400, true, false, null, undefined, -7, 0.1, 2147483647, -2147483648, 2147483648, 4294967295, 9007199254740993, 5e-324, 1.7976931348623157e308, 0x10, 1_000]; }
const a = make(), b = make();
print(a === b, a.length, b.length, Array.isArray(a), Object.getPrototypeOf(a) === Array.prototype);
print(a.map((x) => typeof x).join());
print(a.map((x) => (Object.is(x, -0) ? "-0" : String(x))).join());
print(Object.is(a[2], -0), 1 / a[2], a[3], a[4], 8 in a, a[8], a.indexOf(undefined), a.includes(-0));
print(a[15] === 9007199254740992, a[16] > 0, a[17] * 2, Number.isInteger(a[13]), (a[14] | 0), a[14] >>> 0);

// A mutation of one is not seen by the next one made.
a[0] = 99;
a.push("x");
a.length = 3;
a.sort();
print(a.join(), b.length, b[0], make()[0], make().length);
Object.freeze(b);
print(Object.isFrozen(b), Object.isFrozen(make()), make().pop(), make().reverse()[0]);

// Re-evaluated in a loop: distinct arrays, each changed on its own.
const seen = [];
for (let i = 0; i < 4; i++) {
  const x = [1, 2, 3, 4];
  x[i] = -1;
  x.push(i);
  seen.push(x);
}
print(seen.map((x) => x.join()).join(" | "), seen[0] === seen[1], new Set(seen).size);

// The forms a minifier writes: `!0`, `!1`, `void 0`.
const m = [!0, !1, void 0, -0.5, +3, -(-1), 1, 2];
print(m.map((x) => (Object.is(x, -0) ? "-0" : String(x))).join(), m.length);

// `undefined` that is a binding is not the constant.
function shadow(undefined) { return [undefined, 1, 2, 3, 4]; }
print(shadow(5).join(), shadow().join());
{
  let undefined = "u";
  print([undefined, 1, 2, 3, 4].join());
}

// Literals that are not all constants are built as before: a string, a hole, a spread, a name.
const s = "s";
print([1, "a", 3, 4].join(), [1, , 3, 4].length, 1 in [1, , 3, 4], [1, ...[2, 3], 4].join(), [1, s, 3, 4].join());
print([NaN, Infinity, -Infinity, 1].map(String).join());

// Inside a generator, an async function, a class field, an arrow.
function* gen() { yield [1, 2, 3, 4]; yield [1, 2, 3, 4]; }
const [g1, g2] = [...gen()];
g1[0] = 0;
print(g1.join(), g2.join(), g1 === g2);
async function later() { await null; return [5, 6, 7, 8]; }
later().then((r) => print("async", r.join()));
class K { f = [0.5, 0.25, 0.125, 0.0625]; }
const k1 = new K(), k2 = new K();
k1.f[0] = 1;
print(k1.f.join(), k2.f.join(), k1.f === k2.f);
const arrow = () => [true, false, null, 0];
print(arrow() === arrow(), arrow().join());

// The threshold: two elements make a template (`TEMPLATE_MIN`), one is built as before.
function one() { return [7]; }
function two() { return [7, 8]; }
const o1 = one(), t2 = two();
o1.push(1);
t2.push(1);
print(one().length, two().length, o1.join(), t2.join(), one() === one(), two() === two());

// Nested: each inner literal of constants is a template of its own, the outer one is built as
// before, and every evaluation gives new arrays at both levels.
function grid() { return [[1, 2, 3], [4.5, 5.5, 6.5], [true, null, undefined], [7]]; }
const g = grid(), h = grid();
g[0][0] = 100;
g[1].push(7.5);
print(g[0] === h[0], g === h, g.length, h[0].join(), g[0].join(), h[1].length, g[1].length, String(h[2]), grid()[3].length);
print(JSON.stringify(grid()), JSON.stringify([[[1, 2], [3, 4]], [[5, 6], [7, 8]]]));
