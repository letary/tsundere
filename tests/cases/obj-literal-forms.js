// Object literals: method shorthand, getters and setters, computed keys, spread, repeated keys.
let reads = 0;
const o = {
  base: 10,
  twice() {
    return this.base * 2;
  },
  get counted() {
    reads++;
    return this.base + reads;
  },
  set counted(v) {
    this.base = v;
  },
  ["comp" + "uted"]: 1,
  [1 + 1]: "two",
};
print(o.twice(), o.counted, o.counted, reads, o.computed, o[2], o["2"]);
o.counted = 100;
print(o.base, o.counted);

// keys are converted in order, each before its value
const order = [];
const k = (n) => {
  order.push("key " + n);
  return "k" + n;
};
const v = (n) => {
  order.push("value " + n);
  return n;
};
const ordered = { [k(1)]: v(1), plain: v(2), [k(3)]: v(3) };
print(order.join(", "), ordered.k1, ordered.plain, ordered.k3);

// a repeated key: the last definition wins, in the first one's place
const dup = { a: 1, b: 2, a: 3 };
const getset = { x: 1, get x() { return "getter"; } };
const back = { get y() { return "getter"; }, y: "data" };
print(dup.a, dup.b, getset.x, back.y);

// spread copies own enumerable properties, running getters; later keys win
const src = { a: 1, get b() { return "got b"; } };
const spread = { z: 0, ...src, a: "over", ...null, ...undefined, ...{ c: 3 } };
print(spread.z, spread.a, spread.b, spread.c);
const fromArray = { ...[10, 20] };
const fromString = { ..."hi" };
print(fromArray[0], fromArray[1], fromArray.length, fromString[0], fromString[1]);
// a copied getter is a plain value in the copy
let calls = 0;
const lazy = { get v() { return ++calls; } };
const snap = { ...lazy };
print(snap.v, snap.v, calls);

// every own key is copied, integer-like ones too
const mixed = { b: 1, 10: 1, a: 1, 2: 1 };
const re = { ...mixed };
let keys = "";
const names = ["2", "10", "b", "a"];
for (let i = 0; i < names.length; i++) keys += names[i] in re ? names[i] : "-";
print(keys);

// methods see `this`; arrows in methods too
const counter = {
  n: 0,
  inc() {
    const step = () => this.n++;
    step();
    step();
    return this;
  },
};
print(counter.inc().inc().n);

// getters and setters defined under computed keys, and a literal with many properties after
// a computed one
const name = "dyn";
const acc = {
  get [name]() {
    return "computed getter";
  },
  [name + "2"]: 2,
  p0: 0, p1: 1, p2: 2, p3: 3, p4: 4, p5: 5, p6: 6, p7: 7, p8: 8, p9: 9,
};
let s = 0;
for (let i = 0; i < 10; i++) s += acc["p" + i];
print(acc.dyn, acc.dyn2, s);
