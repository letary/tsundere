// A call with more arguments than a call instruction carries (255 and up): through apply,
// Reflect, a spread, bind, a constructor.
const big = Array.from({ length: 10000 }, (_, i) => 65 + (i % 26));
const count = (...a) => a.length;
function viaArguments() { return arguments.length + ":" + arguments[9999]; }
class Bag { constructor(...items) { this.n = items.length; this.last = items[items.length - 1]; } }
console.log(String.fromCharCode.apply(null, big).length, String.fromCharCode(...big).slice(0, 5));
console.log(Math.max.apply(null, big), Math.min(...big), count.apply(null, big), count(...big), viaArguments.apply(null, big));
console.log(Reflect.apply(count, null, big), Reflect.construct(Bag, big).n, new Bag(...big).last);
console.log(count.bind(null, 1, 2).apply(null, big), count.call(null, ...big));
for (const n of [254, 255, 256, 257, 1000]) {
  const a = big.slice(0, n);
  console.log(n, count.apply(null, a), count(...a), Math.max.apply(null, a), [].concat.apply([], a.map((x) => [x])).length);
}
// Too many is the stack's RangeError, not a crash.
try {
  count.apply(null, { length: 2 ** 31 });
} catch (e) {
  console.log(e.constructor.name);
}
const pushed = [];
pushed.push.apply(pushed, big);
console.log(pushed.length, pushed[9999]);
