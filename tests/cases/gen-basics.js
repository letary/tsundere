// Generators: the object a call makes, next / return / throw, values sent in, try / finally
// around a yield, loops and closures that live across yields, generator methods, yield*.

const show = (r) => `${r.value}:${r.done}`;

function* count(from, to) {
  for (let i = from; i <= to; i++) yield i;
  return "end";
}
const g = count(1, 3);
print(typeof g, typeof g.next, g[Symbol.iterator]() === g);
print(show(g.next()), show(g.next()), show(g.next()), show(g.next()), show(g.next()));
print([...count(1, 4)].join(","), Math.max(...count(3, 6)));
let sum = 0;
for (const x of count(1, 100)) sum += x;
const [a, b, ...rest] = count(10, 14);
print(sum, a, b, rest.join(","));

// Nothing of the body runs before the first next; parameter defaults run at the call.
const log = [];
function* lazy(x = log.push("default")) {
  log.push("body");
  yield x;
}
const lz = lazy();
log.push("made");
lz.next();
print(log.join(" "));

// Values sent in; the first one is dropped.
function* echo() {
  let got = yield "ready";
  while (got !== "stop") got = yield "got " + got;
  return "stopped";
}
const e = echo();
print(show(e.next("dropped")), show(e.next("a")), show(e.next("b")), show(e.next("stop")), show(e.next("late")));

// return() and throw(), with and without a try around the yield.
function* guarded() {
  try {
    yield 1;
    yield 2;
  } catch (err) {
    yield "caught " + err;
  } finally {
    log.push("cleanup");
  }
  yield "after";
}
log.length = 0;
let it = guarded();
print(show(it.next()), show(it.throw("boom")), show(it.next()), show(it.next()), log.join(","));
log.length = 0;
it = guarded();
print(show(it.next()), show(it.return("early")), show(it.next()), log.join(","));
it = guarded();
print(show(it.return("unstarted")), show(it.next()), log.length);
it = guarded();
try {
  it.throw(new Error("before start"));
} catch (err) {
  print(err.message, show(it.next()));
}
function* plain() {
  yield 1;
  yield 2;
}
it = plain();
it.next();
try {
  it.throw(new RangeError("uncaught inside"));
} catch (err) {
  print(err instanceof RangeError, show(it.next()));
}
// A yield inside finally, and a return that a finally overrides.
function* stubborn() {
  try {
    yield "work";
  } finally {
    yield "in finally";
    log.push("finally done");
  }
}
log.length = 0;
it = stubborn();
print(show(it.next()), show(it.return("r")), show(it.next()), show(it.next()), log.join(","));
function* overrides() {
  try {
    yield 1;
  } finally {
    return "from finally";
  }
}
it = overrides();
it.next();
print(show(it.return("ignored")));

// A local assigned from a yield is not written by return().
function* keeps() {
  let x = "initial";
  try {
    x = yield 1;
  } finally {
    log.push("x=" + x);
  }
}
log.length = 0;
it = keeps();
it.next();
it.return("sent");
print(log.join(","));

// State across yields: closures, nested loops, objects, a generator that makes generators.
function* fib() {
  let [x, y] = [0, 1];
  for (;;) {
    yield x;
    [x, y] = [y, x + y];
  }
}
const first = [];
for (const v of fib()) {
  if (v > 50) break;
  first.push(v);
}
print(first.join(" "));
function* pairs(xs, ys) {
  for (const x of xs) for (const y of ys) yield () => x + y;
}
print([...pairs(["a", "b"], ["1", "2", "3"])].map((f) => f()).join(","));
function* tree(node) {
  if (!node) return;
  yield* tree(node.left);
  yield node.v;
  yield* tree(node.right);
}
const leaf = (v) => ({ v, left: null, right: null });
print([...tree({ v: 4, left: { v: 2, left: leaf(1), right: leaf(3) }, right: leaf(5) })].join(""));
function* take(n, source) {
  let i = 0;
  for (const v of source) {
    if (i++ >= n) return;
    yield v;
  }
}
print([...take(7, fib())].join(","), [...take(2, "héllo")].join(""), [...take(5, [1, 2])].length);

// yield* over arrays, strings and iterables; a return while it runs ends the generator.
log.length = 0;
const closable = {
  [Symbol.iterator]() {
    let i = 0;
    return { next: () => ({ done: false, value: i++ }) };
  },
};
function* outer() {
  yield* [1, 2];
  yield* "ab";
  try {
    yield* closable;
  } finally {
    log.push("outer finally");
  }
}
it = outer();
const seen = [];
for (let i = 0; i < 6; i++) seen.push(it.next().value);
print(seen.join(","), show(it.return("bye")), log.join(","));

// Generator methods of classes and literals; `this` and arguments inside.
class Bag {
  constructor(...items) {
    this.items = items;
  }
  *[Symbol.iterator]() {
    for (const x of this.items) yield x;
  }
  *doubled() {
    for (const x of this) yield x * 2;
  }
  static *range(n) {
    for (let i = 0; i < n; i++) yield i;
  }
}
const bag = new Bag(3, 1, 2);
print([...bag].join(""), [...bag.doubled()].join(""), [...Bag.range(4)].join(""));
const lit = {
  base: 10,
  *gen(n) {
    for (let i = 0; i < n; i++) yield this.base + i;
  },
};
print([...lit.gen(3)].join(","));
const anon = function* (...xs) {
  yield xs.length;
  yield* xs;
};
print([...anon(7, 8)].join(","));

// Errors: running twice, new, a foreign receiver.
function* selfish() {
  try {
    me.next();
  } catch (err) {
    yield err instanceof TypeError;
  }
}
const me = selfish();
print(show(me.next()));
try {
  new count(1, 2);
} catch (err) {
  print(err instanceof TypeError);
}
try {
  g.next.call({});
} catch (err) {
  print(err instanceof TypeError);
}
print(Object.getPrototypeOf(count(0, 0)) === count.prototype, Object.keys(count(0, 0)).length);
