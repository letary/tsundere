// The typed arrays' statics `of` and `from`, and the methods that make a typed array from another
// or move its elements: map, filter, sort (numeric by default, a comparator otherwise),
// toSorted, toReversed, with, copyWithin; their common prototype; V8's messages.
const t = (f) => {
  try {
    const r = f();
    return ArrayBuffer.isView(r) ? Object.prototype.toString.call(r) + " " + r.join() : String(r);
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const types = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];

// of: what the bundles call first, with sixteen arguments.
const m = Float32Array.of(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0.5, -2, 3.25, 1);
print(m.length, m.join(), m instanceof Float32Array, Float32Array.of().length);
for (const T of types) print(T.name, t(() => T.of(300, -1.5, "7", NaN)));
print(t(() => Float32Array.of.call(1, 2)), t(() => Float32Array.of.call(undefined)), Float32Array.of.length, Float32Array.from.length);
print(Uint8Array.of.call(Int16Array, -1).constructor === Int16Array, t(() => Int16Array.from.call(Uint8Array, [256, 257])));

// from: an array, an iterable, an array-like, a string, another typed array; with a map function.
print(t(() => Float32Array.from([1.5, 2, "3"])), t(() => Uint32Array.from(new Set([1, 2, 2, 3]))), t(() => Int8Array.from({ length: 3, 0: 1, 2: 200 })));
print(t(() => Uint16Array.from("123")), t(() => Float64Array.from(new Float32Array([0.5, 0.25]))), t(() => Int32Array.from(5)));
function* gen() {
  yield 10;
  yield 20;
}
print(t(() => Uint8Array.from(gen())));
const seen = [];
print(
  t(() =>
    Int16Array.from(
      [1, 2, 3],
      function (v, k) {
        seen.push(k + ":" + v + ":" + this.mul);
        return v * this.mul;
      },
      { mul: 3 },
    ),
  ),
  seen.join(),
);
print(t(() => Float32Array.from([1], {})), t(() => Float32Array.from([1], 2)), t(() => Float32Array.from(null)), t(() => Float32Array.from()));

// map, filter
const src = new Int16Array([5, -3, 8, 0, 300]);
const args = [];
print(
  t(() =>
    src.map(function (v, k, a) {
      args.push(k + (a === src ? "" : "?"));
      return v * 2 + this.add;
    }, { add: 1 }),
  ),
  args.join(),
);
print(t(() => new Uint8Array([1, 2, 3]).map((v) => v * 100)), t(() => new Float32Array([1, 2]).map((v) => v / 3)), t(() => src.map(String)));
print(t(() => src.filter((v) => v > 0)), t(() => src.filter(() => false)), t(() => new Float64Array([NaN, 1, NaN]).filter(Number.isNaN)));
print(t(() => src.map(1)), t(() => src.filter()), t(() => Float32Array.prototype.map.call([1], (x) => x)), t(() => Int8Array.prototype.filter.call({ length: 0 }, (x) => x)));
print(src.map((v) => v).constructor === Int16Array, src.filter((v) => v).buffer !== src.buffer);

// sort: numeric, -0 before +0, NaN last; a comparator, stable; the result is the array itself.
const fl = new Float64Array([3, -0, 0, NaN, -Infinity, 1, Infinity, -2.5, NaN]);
print(fl.sort() === fl, fl.join(), Object.is(fl[2], -0), Object.is(fl[3], 0));
print(t(() => new Uint8Array([10, 9, 1, 100, 2]).sort()), t(() => new Int32Array([10, -9, 1, -100, 2]).sort((a, b) => b - a)));
print(t(() => new Uint8Array([3, 1, 2]).sort((a, b) => (a < b ? 1 : a > b ? -1 : 0))), t(() => new Uint8Array([3, 1, 2]).sort(() => NaN)));
const pairs = new Uint16Array([21, 11, 22, 12, 23, 13]);
print(t(() => pairs.sort((a, b) => (a % 10) - (b % 10))));
print(t(() => new Float32Array([2, 1]).sort(1)), t(() => new Float32Array([2, 1]).sort(null)), t(() => Float32Array.prototype.sort.call([2, 1])));
let calls = 0;
print(
  t(() =>
    new Int8Array([4, 3, 2, 1]).sort(() => {
      if (++calls === 2) throw new Error("stop");
      return 0;
    }),
  ),
);
// toSorted, toReversed, with: copies.
const orig = new Int8Array([3, 1, 2]);
const ts = orig.toSorted();
print(t(() => ts), t(() => orig), ts.constructor === Int8Array, t(() => orig.toSorted((a, b) => b - a)), t(() => orig.toSorted("x")));
print(t(() => orig.toReversed()), t(() => orig), t(() => new Float32Array(0).toReversed()));
print(t(() => orig.with(0, 9)), t(() => orig.with(-1, 7)), t(() => orig.with(1, "5")), t(() => orig), t(() => new Uint8Array([1]).with(0, 300)));
print(t(() => orig.with(3, 1)), t(() => orig.with(-4, 1)), t(() => orig.with(0, { valueOf: () => 4 })));
print(t(() => orig.with(5, { valueOf: () => {
  throw new Error("value first");
} })));

// copyWithin
const cw = () => new Uint8Array([1, 2, 3, 4, 5]);
print(t(() => cw().copyWithin(0, 3)), t(() => cw().copyWithin(1, 0, 3)), t(() => cw().copyWithin(-2)), t(() => cw().copyWithin(0, -2, -1)), t(() => cw().copyWithin(2, 4, 1)));
const self = cw();
print(self.copyWithin(1, 2) === self, t(() => new Float64Array([0.5, 1.5, 2.5]).copyWithin(1, 0)), t(() => cw().copyWithin(10, 0)), t(() => cw().copyWithin(0, 1, 10)));

// The common prototype and the tag.
const TA = Object.getPrototypeOf(Int8Array.prototype);
print(types.every((T) => Object.getPrototypeOf(T.prototype) === TA), Object.getPrototypeOf(TA) === Object.prototype, typeof TA.map, Object.hasOwn(Float32Array.prototype, "map"));
print(JSON.stringify(Object.getOwnPropertyNames(Float32Array.prototype).sort()), TA[Symbol.toStringTag], Object.prototype.toString.call(new Uint8ClampedArray(1)), new Float64Array(1)[Symbol.toStringTag]);
print(Float32Array.prototype.BYTES_PER_ELEMENT, Float64Array.BYTES_PER_ELEMENT, TA[Symbol.iterator] === TA.values, [...new Uint8Array([7, 8])].join());
