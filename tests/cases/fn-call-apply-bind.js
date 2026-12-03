// Function.prototype.call / apply / bind: `this` and arguments; partial application; the name
// and length of a bound function; `new` on a bound function; `instanceof` through one.
function show(a, b, c) {
  return `${this && this.tag}:${a},${b},${c}`;
}
const obj = { tag: "o" };
print(show.call(obj, 1, 2, 3), show.call(undefined, 1), show.apply(obj, [4, 5]), show.apply(obj), show.apply(obj, null));
print(show.apply(obj, { length: 2, 0: "x", 1: "y" }));

const bound = show.bind(obj, "p1");
print(bound(2, 3), bound.name, bound.length, typeof bound);
const twice = bound.bind({ tag: "ignored" }, "p2");
print(twice("p3"), twice.name, twice.length);
// a bound method keeps its `this` wherever it is called from
const detached = { tag: "d", get() { return this.tag; } };
const getD = detached.get.bind(detached);
const holder = { tag: "h", getD };
print(getD(), holder.getD(), [1, 2].map(getD).join());

// `new` on a bound function: the bound `this` is ignored, the bound arguments come first
function Pair(a, b) {
  this.a = a;
  this.b = b;
}
const PairWith1 = Pair.bind({ ignored: true }, 1);
const p = new PairWith1(2);
print(p.a, p.b, p.ignored, p instanceof Pair, p instanceof PairWith1);
// a bound class constructs the class
class K {
  constructor(x) {
    this.x = x;
  }
}
const BoundK = K.bind(null, 42);
const kk = new BoundK();
print(kk.x, kk instanceof K, kk instanceof BoundK);

// call and apply on natives and arrows
print(Math.max.call(null, 1, 9, 3), Math.max.apply(null, [4, 8, 2]), ((x) => x * 2).call(null, 21));
const arrow = () => typeof this;
print(arrow.call({}), arrow.bind({})());

// a bound function's own properties, and the target's length less the bound arguments
const b2 = show.bind(null, 1, 2, 3, 4);
b2.extra = "e";
print(b2.length, b2.extra, show.bind().length, show.bind().name);

// errors
try {
  show.call.call(5);
} catch (e) {
  print(e.name);
}
try {
  show.bind.call({});
} catch (e) {
  print(e.name, e.message);
}
// a bound function's target throws through it
const boom = function () {
  throw new TypeError("inside");
}.bind(null);
try {
  boom();
} catch (e) {
  print(e.name, e.message);
}
