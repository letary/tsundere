// The lazy iterator helpers: map, filter, take, drop, flatMap, on builtin iterators, generators
// and plain iterator objects; laziness, the index argument, what the helper object is.
const log = [];
function make(n) {
  let i = 0;
  const o = {
    next() {
      log.push("next " + i);
      return i < n ? { value: i++, done: false } : { value: "end", done: true };
    },
    return() {
      log.push("return");
      return {};
    },
  };
  return Object.setPrototypeOf(o, Iterator.prototype);
}

console.log([1, 2, 3].values().map((x, i) => x * 10 + i).toArray().join());
console.log([1, 2, 3, 4, 5, 6].values().filter((x, i) => x % 2 === 0 && i > 1).toArray().join());
console.log([1, 2, 3].values().take(2).toArray().join(), [1, 2, 3].values().take(0).toArray().length);
console.log([1, 2, 3].values().drop(2).toArray().join(), [1, 2].values().drop(5).toArray().length);
console.log([1, 2, 3].values().take(Infinity).toArray().join(), [1, 2, 3].values().drop(0).toArray().join());
console.log([1, 2].values().take(1.9).toArray().join(), [1, 2].values().drop(-0.5).toArray().join());
console.log([1, 2, 3].values().flatMap((x, i) => (x === 2 ? [] : [x, i, "s"])).toArray().join());
console.log(new Set(["a", "b"]).values().flatMap((x) => new Map([[x, 1]]).keys()).toArray().join());
console.log(["ab", "c"].values().flatMap((x) => x[Symbol.iterator]()).toArray().join());

// Generators are iterators: the helpers are on their chain.
function* gen() {
  yield 1;
  yield 2;
  yield 3;
}
console.log(gen().map((x) => x * x).filter((x) => x > 1).toArray().join());
console.log(gen().drop(1).take(1).toArray().join());

// Lazy: nothing runs until next is called, and only as far as needed.
log.length = 0;
const lazy = make(10).map((x) => {
  log.push("map " + x);
  return x;
});
console.log(log.length);
console.log(JSON.stringify(lazy.next()), log.join("|"));
log.length = 0;
const t = make(10).take(2);
console.log(JSON.stringify(t.next()), JSON.stringify(t.next()), JSON.stringify(t.next()), log.join("|"));
log.length = 0;
const d = make(4).drop(2);
console.log(JSON.stringify(d.next()), log.join("|"));
log.length = 0;
console.log(JSON.stringify(make(2).filter(() => false).next()), log.join("|"));

// The helper object.
const h = [1].values().map((x) => x);
const hp = Object.getPrototypeOf(h);
console.log(Object.getPrototypeOf(hp) === Iterator.prototype, hp[Symbol.toStringTag], String(h));
console.log(Object.getOwnPropertyNames(hp).join(), hp.next.length, hp.return.length, hp.next.name, hp.return.name);
console.log(h[Symbol.iterator]() === h, h.next !== [].values().next);
console.log(JSON.stringify(h.next()), JSON.stringify(h.next()), JSON.stringify(h.next()));
for (const x of [5, 6].values().map((x) => x + 1)) console.log(x);
console.log([...gen().map(String)].join("-"));
const [a, b] = gen().map((x) => -x);
console.log(a, b);
console.log(Array.from([1, 2].values().map((x) => x * 3)).join());

// Methods on the prototype.
for (const name of ["map", "filter", "take", "drop", "flatMap"]) {
  const f = Iterator.prototype[name];
  const desc = Object.getOwnPropertyDescriptor(Iterator.prototype, name);
  console.log(name, f.length, f.name, desc.writable, desc.enumerable, desc.configurable);
}

// The values each helper is given back: the result objects are new each time.
const it = [1, 2].values().map((x) => ({ x }));
const r1 = it.next();
const r2 = it.next();
console.log(r1 !== r2, r1.value.x, r2.value.x, Object.keys(r1).join());
