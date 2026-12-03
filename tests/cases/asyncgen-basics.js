// Async generators: the object a call makes and its prototypes, next / return / throw on a
// generator not started, suspended and done, `yield` and `return` awaiting their operands,
// try / finally around a yield, methods of classes and literals.

const out = (...xs) => console.log(...xs);
const show = (r) => `${r.value}:${r.done}`;

async function* count(from, to) {
  for (let i = from; i <= to; i++) yield i;
  return "end";
}

// --- the object and its prototypes
const it = count(1, 2);
const AsyncGeneratorFunctionPrototype = Object.getPrototypeOf(count);
const AsyncGeneratorPrototype = AsyncGeneratorFunctionPrototype.prototype;
const AsyncIteratorPrototype = Object.getPrototypeOf(AsyncGeneratorPrototype);
console.log(typeof it, Object.prototype.toString.call(it), Object.prototype.toString.call(count));
console.log(Object.getPrototypeOf(it) === count.prototype, Object.getPrototypeOf(count.prototype) === AsyncGeneratorPrototype);
console.log(AsyncGeneratorPrototype.constructor === AsyncGeneratorFunctionPrototype, Object.getPrototypeOf(AsyncGeneratorFunctionPrototype) === Function.prototype);
console.log(AsyncIteratorPrototype[Symbol.asyncIterator].call(it) === it, Object.getPrototypeOf(AsyncIteratorPrototype) === Object.prototype);
console.log(it[Symbol.asyncIterator]() === it, typeof it[Symbol.iterator], "prototype" in count, count.prototype.constructor === AsyncGeneratorFunctionPrototype);
console.log(Object.getOwnPropertyNames(AsyncGeneratorPrototype).sort().join(), AsyncGeneratorPrototype.next.length, AsyncGeneratorPrototype.return.name);
try {
  new count();
} catch (e) {
  console.log("new:", e instanceof TypeError);
}
// An async function has no prototype of its own, and inherits from its own kind.
async function af() {}
function* sg() {}
console.log(af.prototype, Object.prototype.toString.call(af), Object.getPrototypeOf(af) === Object.getPrototypeOf(async () => {}));
console.log(Object.prototype.toString.call(sg), Object.getPrototypeOf(sg).prototype === Object.getPrototypeOf(sg.prototype));

// --- next: each call returns a promise; nothing runs before the first
async function* lazy() {
  out("body starts");
  const sent = yield "first";
  out("sent", sent);
  return "done";
}
const lz = lazy();
out("made");
const p1 = lz.next("dropped");
out("after next", p1 instanceof Promise);
p1.then((r) => out("p1", show(r)));
lz.next("hello").then((r) => out("p2", show(r)));
lz.next().then((r) => out("p3", show(r)));

// --- return and throw before the start, after the end, at a yield
async function* guarded() {
  try {
    out("guarded body");
    yield 1;
    yield 2;
  } catch (e) {
    out("caught", e);
    yield "after catch";
  } finally {
    out("guarded finally");
  }
}
const g1 = guarded();
g1.return("before start").then((r) => out("g1 return", show(r)));
g1.next().then((r) => out("g1 next", show(r)));
const g2 = guarded();
g2.throw("boom").then(null, (e) => out("g2 throw rejects", e));
g2.next().then((r) => out("g2 next", show(r)));
const g3 = guarded();
g3.next().then((r) => out("g3 a", show(r)));
g3.throw("inside").then((r) => out("g3 throw", show(r)));
g3.next().then((r) => out("g3 b", show(r)));
g3.next().then((r) => out("g3 c", show(r)));
g3.throw("late").then(null, (e) => out("g3 late throw rejects", e));
const g4 = guarded();
g4.next();
g4.return(Promise.resolve("awaited return")).then((r) => out("g4 return", show(r)));
const g5 = guarded();
g5.next();
g5.return(Promise.reject("rejected return")).then(null, (e) => out("g5 caught at the yield, rejects with", e));

// --- yield and return await their operands; a rejected one throws at the yield
async function* awaits() {
  const x = yield Promise.resolve("yielded promise");
  out("x", x);
  try {
    yield Promise.reject(new Error("rejected operand"));
  } catch (e) {
    out("operand threw", e.message);
  }
  return Promise.resolve("returned promise");
}
const aw = awaits();
aw.next().then((r) => out("aw 1", show(r)));
aw.next("X").then((r) => out("aw 2", show(r)));
aw.next().then((r) => out("aw 3", show(r)));

// --- finally runs on return, and can override it or yield again
async function* stubborn() {
  try {
    yield "work";
  } finally {
    yield "in finally";
    out("finally done");
  }
}
const st = stubborn();
st.next().then((r) => out("st 1", show(r)));
st.return("r").then((r) => out("st 2", show(r)));
st.next().then((r) => out("st 3", show(r)));
st.next().then((r) => out("st 4", show(r)));

// --- methods: classes, literals, static, computed names, `this` and arguments
class Bag {
  constructor(...items) {
    this.items = items;
  }
  async *[Symbol.asyncIterator]() {
    for (const x of this.items) yield await x;
  }
  static async *range(n) {
    for (let i = 0; i < n; i++) yield i;
  }
}
const lit = {
  base: 10,
  async *gen(...xs) {
    for (const x of xs) yield this.base + x;
  },
};
const collect = async (iterable) => {
  const xs = [];
  for await (const x of iterable) xs.push(x);
  return xs.join(",");
};
(async () => {
  out("bag", await collect(new Bag(1, Promise.resolve(2), 3)));
  out("range", await collect(Bag.range(3)));
  out("lit", await collect(lit.gen(1, 2)));
  const anon = async function* () {};
  out("names", count.name, lit.gen.name, Bag.range.name, anon.name, count.length, lit.gen.length);
})();

// --- the methods on something that is no async generator reject
AsyncGeneratorPrototype.next.call({}).then(null, (e) => out("next on {}:", e instanceof TypeError));
AsyncGeneratorPrototype.return.call(sg()).then(null, (e) => out("return on a generator:", e instanceof TypeError));

// --- the constructors of the function kinds, reached through their prototypes (no globals)
const kinds = [count, sg, af].map((f) => Object.getPrototypeOf(f).constructor);
console.log(kinds.map((k) => k.name).join(), kinds.map((k) => k.length).join(), kinds.every((k) => k !== Function && typeof k === "function"));
console.log(kinds[0].prototype === AsyncGeneratorFunctionPrototype, Object.getOwnPropertyDescriptor(AsyncGeneratorFunctionPrototype, "constructor").writable);
