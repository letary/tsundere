// Private fields: read and written in place, compound assignments and updates, initialisers in
// order with the public fields (`this` and the earlier fields in scope, an anonymous function
// named after its field), undefined without one; two evaluations of one class body have
// different names; a receiver without the name is a TypeError for a read and a write, which
// never adds it.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

class Counter {
  #count = 0;
  #step;
  label = "c";
  #twice = this.#count + 2;
  #fn = () => this.#count;
  #anon = function () {};
  constructor(step) {
    this.#step = step;
  }
  tick() {
    this.#count += this.#step;
    return this.#count;
  }
  bump() {
    const before = this.#count++;
    const after = ++this.#count;
    this.#count -= 1;
    this.#count *= 10;
    this.#count **= 1;
    this.#count %= 7;
    this.#count <<= 2;
    this.#count |= 1;
    return [before, after, this.#count].join(",");
  }
  logical() {
    this.#step ||= 100;
    const a = this.#step;
    this.#step &&= 0;
    const b = this.#step;
    this.#step ??= 5;
    const c = this.#step;
    this.#step = null;
    this.#step ??= 6;
    return [a, b, c, this.#step].join(",");
  }
  info() {
    return [this.#twice, this.#fn(), this.#fn.name, this.#anon.name, typeof this.#step, this.label].join(",");
  }
  static peek(o) {
    return o.#count;
  }
  static poke(o, v) {
    o.#count = v;
    return o.#count;
  }
}

const c = new Counter(3);
console.log("tick", c.tick(), c.tick());
console.log("bump", c.bump());
console.log("info", c.info());
console.log("logical", new Counter(0).logical(), new Counter(4).logical());
attempt("peek", () => Counter.peek(c));
attempt("poke", () => Counter.poke(c, 41));
attempt("peek plain", () => Counter.peek({ count: 1 }));
attempt("poke plain", () => Counter.poke({}, 1));
const plain = {};
attempt("poke adds nothing", () => {
  try {
    Counter.poke(plain, 1);
  } catch {}
  return Object.keys(plain).length;
});
attempt("peek undefined", () => Counter.peek(undefined));
attempt("poke null", () => Counter.poke(null, 1));
attempt("peek number", () => Counter.peek(5));
attempt("peek string", () => Counter.peek("count"));
attempt("peek prototype", () => Counter.peek(Counter.prototype));
attempt("peek inheritor", () => Counter.peek(Object.create(c)));

// Each evaluation of a class body makes its own names.
function makeClass() {
  return class {
    #v = 1;
    static read(o) {
      return o.#v;
    }
  };
}
const K1 = makeClass();
const K2 = makeClass();
attempt("same evaluation", () => K1.read(new K1()));
attempt("other evaluation", () => K1.read(new K2()));

// A read site that sees many shapes and two classes' names stays right.
class Base {
  #id;
  constructor(id) {
    this.#id = id;
  }
  id() {
    return this.#id;
  }
}
class A extends Base {
  a = 1;
}
class B extends Base {
  b = 1;
  c = 2;
}
class C2 extends Base {}
let sum = 0;
const objs = [new A(1), new B(2), new C2(3), new Base(4), new A(5)];
for (let i = 0; i < 1000; i++) {
  sum += objs[i % objs.length].id();
}
console.log("polymorphic", sum);
const readers = [K1, K2];
const objects = [new K1(), new K2()];
let hits = 0;
for (let i = 0; i < 100; i++) {
  for (let r = 0; r < 2; r++) {
    for (let o = 0; o < 2; o++) {
      try {
        readers[r].read(objects[o]);
        hits++;
      } catch {}
    }
  }
}
console.log("two evaluations at one site", hits);

// Many fields: past the inline slots and the dictionary limit.
class Wide {
  #a0 = 0; #a1 = 1; #a2 = 2; #a3 = 3; #a4 = 4; #a5 = 5; #a6 = 6; #a7 = 7; #a8 = 8; #a9 = 9;
  sum() {
    return this.#a0 + this.#a1 + this.#a2 + this.#a3 + this.#a4 + this.#a5 + this.#a6 + this.#a7 + this.#a8 + this.#a9;
  }
}
const w = new Wide();
for (let i = 0; i < 70; i++) {
  w["p" + i] = i;
}
console.log("wide", w.sum(), Object.keys(w).length);
