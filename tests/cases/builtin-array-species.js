// Array.prototype's methods on what is not a plain array: the indices an array lacks read from
// its prototypes, a primitive receiver is its wrapper object for the callbacks, the species of
// an array makes the result, and Symbol.isConcatSpreadable decides what concat spreads.

// A hole, or an index past the end, is read from the prototype chain.
Array.prototype[1] = "from Array.prototype";
const holey = [0];
holey.length = 3;
print(holey.join(), holey.indexOf("from Array.prototype"), holey.slice().join("|"), holey.pop(), holey.length);
const short = [0];
print(short[1], short[5], [0, , 2].map((v) => v).join());
delete Array.prototype[1];
print(short[1], [0, , 2].map((v) => v).length);
Object.prototype[3] = "from Object.prototype";
print([1][3], [1, 2, 3, 4][3]);
delete Object.prototype[3];

// An object whose prototype is an array reads that array's elements.
function Wrapped() {}
Wrapped.prototype = [10, 20, 30];
const w = new Wrapped();
w.length = 2;
print(JSON.stringify(Array.prototype.filter.call(w, () => true)), Array.prototype.indexOf.call(w, 20));

// A primitive receiver: the callbacks get its wrapper; its elements are its prototype's.
Boolean.prototype[0] = "zero";
Boolean.prototype.length = 1;
Array.prototype.every.call(false, (v, i, o) => {
  print("every", v, i, typeof o, o instanceof Boolean);
  return true;
});
print(Array.prototype.indexOf.call(true, "zero"), Array.prototype.map.call(true, (v) => v + "!").join());
print(Array.prototype.fill.call(true) instanceof Boolean, Array.prototype.reverse.call(true) instanceof Boolean);
delete Boolean.prototype[0];
delete Boolean.prototype.length;
print(Array.prototype.push.call(true, 1), Array.prototype.concat.call(true)[0] instanceof Boolean);
Array.prototype.forEach.call("ab", (v, i, o) => print("forEach", v, i, typeof o, o instanceof String));
print(Array.prototype.some.call(5, () => true));

// The species: a subclass's methods make its own instances, a constructor's species is asked.
class Sub extends Array {}
const s = Sub.from([1, 2, 3, 4]);
const results = [s.map((x) => x * 2), s.filter((x) => x % 2), s.slice(1), s.splice(0, 1), s.concat([5]), s.flat(), s.flatMap((x) => [x])];
print(results.map((r) => (r instanceof Sub ? "Sub" : "Array") + ":" + r.join()).join(" "));
const made = [];
const custom = [1, 2, 3];
custom.constructor = {
  [Symbol.species]: function (n) {
    made.push(n);
    this.made = true;
  },
};
const r1 = custom.map((x) => x + 1);
const r2 = custom.filter((x) => x > 1);
const r3 = custom.slice(1);
print(made.join(), r1.made, JSON.stringify(r1), JSON.stringify(r2), JSON.stringify(r3), r3.length);
for (const c of [{ [Symbol.species]: null }, undefined]) {
  const a = [1];
  a.constructor = c;
  print(Array.isArray(a.map((x) => x)), a.map((x) => x) instanceof Sub);
}
for (const bad of [1, { [Symbol.species]: 1 }, { [Symbol.species]: () => {} }]) {
  const a = [1];
  a.constructor = bad;
  try {
    a.map((x) => x);
  } catch (e) {
    print("species", typeof bad, e.constructor.name);
  }
}
const poisoned = [1];
Object.defineProperty(poisoned, "constructor", {
  get() {
    throw new Error("poisoned constructor");
  },
});
try {
  poisoned.filter(() => true);
} catch (e) {
  print(e.message);
}

// isConcatSpreadable: an object that says so is spread by its length, an array that says not is
// one element.
const likeArray = { length: 2, 0: "a", 1: "b", [Symbol.isConcatSpreadable]: true };
const notSpread = [1, 2];
notSpread[Symbol.isConcatSpreadable] = false;
const r = [0].concat(likeArray, notSpread, "s", [3, , 5]);
print(r.length, r[1], r[2], Array.isArray(r[3]), r[4], 6 in r, r[7]);
