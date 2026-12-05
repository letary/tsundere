// `of` and `from` on a constructor other than the realm's typed arrays' (a subclass, a function
// of the program's): it is called with the length (TypedArrayCreateFromConstructor), what it
// makes must be a typed array that long, and the values are set one by one; an iterable's are
// listed first, an array-like's read after the call.
class Bytes extends Uint8Array {}
const x = Bytes.of(1, 2, 300);
print(x instanceof Bytes, x.length, x.join());
const y = Bytes.from([4, 5], function (v, k) {
  return v * 10 + k + this.add;
}, { add: 0.5 });
print(y instanceof Bytes, y.join());
const order = [];
const arrayLike = {
  get length() {
    order.push("length");
    return 2;
  },
  get 0() {
    order.push("0");
    return 7;
  },
  get 1() {
    order.push("1");
    return 8;
  },
};
function Made(n) {
  order.push("construct " + n);
  return new Float64Array(n);
}
const z = Float64Array.from.call(Made, arrayLike);
print(z.join(), order.join(", "));
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name;
  }
};
print(t(() => Uint8Array.of.call(function () { return {}; }, 1)));
print(t(() => Uint8Array.of.call(function () { return new Uint8Array(1); }, 1, 2)));
print(t(() => Uint8Array.from.call(Array, [1])));
print(t(() => Bytes.from(null)));
