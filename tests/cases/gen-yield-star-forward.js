// `yield*` in a generator hands what the generator is resumed with to the inner iterator: the
// values `next` sends, a `throw` to its `throw` (closing an iterator that has none, then a
// TypeError), a `return` to its `return`; the inner results come out as they are, and the
// expression's value is what the inner iterator returns.

const show = (r) => `${r.value}:${r.done}`;
const log = [];

// --- sent values reach an inner generator, and its return value is the expression's
function* inner() {
  const a = yield "i1";
  log.push("inner got " + a);
  const b = yield "i2";
  log.push("inner got " + b);
  return "inner result";
}
function* outer() {
  const r = yield* inner();
  log.push("outer got " + r);
  return "outer result";
}
let it = outer();
console.log(show(it.next("lost")), show(it.next("A")), show(it.next("B")), show(it.next()), log.join("; "));

// --- the same through a hand-written iterator: its results are the generator's, as they are
const calls = [];
const handmade = {
  [Symbol.iterator]() {
    return this;
  },
  n: 0,
  next(...args) {
    calls.push("next(" + args.map(String).join(",") + ")");
    return (this.last = this.n < 2 ? { value: "h" + this.n++, done: false, extra: true } : { value: "h-end", done: true });
  },
};
function* overHandmade() {
  const r = yield* handmade;
  calls.push("result " + r);
}
it = overHandmade();
const first = it.next("x");
console.log(first === handmade.last, first.extra, show(it.next("y")), show(it.next("z")), calls.join(" "));

// --- throw: to the inner `throw`; without one the inner iterator is closed and it is a TypeError
const events = [];
const withThrow = {
  [Symbol.iterator]() {
    return this;
  },
  next: () => ({ value: "w", done: false }),
  throw(e) {
    events.push("inner throw " + e);
    return { value: "handled " + e, done: false };
  },
  return(v) {
    events.push("inner return " + v);
    return { value: "inner returned", done: true };
  },
};
function* delegateTo(target) {
  try {
    return yield* target;
  } finally {
    events.push("outer finally");
  }
}
it = delegateTo(withThrow);
it.next();
console.log(show(it.throw("E")), show(it.return("R")), show(it.next()), events.join("; "));
events.length = 0;
const noThrow = {
  [Symbol.iterator]() {
    return this;
  },
  next: () => ({ value: "n", done: false }),
  return() {
    events.push("closed");
    return {};
  },
};
it = delegateTo(noThrow);
it.next();
try {
  it.throw("E2");
} catch (e) {
  console.log(e instanceof TypeError, events.join("; "), show(it.next()));
}
// A `throw` the inner iterator answers with done: the value of the `yield*`.
function* catches() {
  const v = yield* {
    [Symbol.iterator]() {
      return this;
    },
    next: () => ({ value: 1, done: false }),
    throw: (e) => ({ value: "caught " + e, done: true }),
  };
  yield "after: " + v;
}
it = catches();
it.next();
console.log(show(it.throw("Q")), show(it.next()));

// --- return: without an inner `return` the generator returns the value; with one that is
// not done the generator goes on yielding
events.length = 0;
function* plainDelegate(target) {
  try {
    yield* target;
    events.push("not reached");
  } finally {
    events.push("plain finally");
  }
}
it = plainDelegate({
  [Symbol.iterator]() {
    return this;
  },
  next: () => ({ value: 0, done: false }),
});
it.next();
console.log(show(it.return("no inner return")), events.join("; "));
let refusals = 0;
it = plainDelegate({
  [Symbol.iterator]() {
    return this;
  },
  next: () => ({ value: "busy", done: false }),
  return: (v) => (refusals++ < 1 ? { value: "not yet " + v, done: false } : { value: "now " + v, done: true }),
});
it.next();
console.log(show(it.return("r1")), show(it.return("r2")), show(it.next()), refusals);

// --- the inner generator sees throw and return as its own
events.length = 0;
function* innerGuarded() {
  try {
    yield 1;
    yield 2;
  } catch (e) {
    events.push("inner caught " + e);
    yield "after catch";
  } finally {
    events.push("inner finally");
  }
}
it = delegateTo(innerGuarded());
console.log(show(it.next()), show(it.throw("X")), show(it.next()), events.join("; "));
events.length = 0;
it = delegateTo(innerGuarded());
it.next();
console.log(show(it.return("stop")), events.join("; "));

// --- protocol errors: a result that is no object, a `next` that throws, a getter on `done`
function* over(target) {
  return yield* target;
}
const bad = (next) => ({
  [Symbol.iterator]() {
    return this;
  },
  next,
});
for (const target of [bad(() => 5), bad(() => { throw new RangeError("next threw"); })]) {
  try {
    over(target).next();
  } catch (e) {
    console.log(e.constructor.name, e.message.includes("not an object") || e.message);
  }
}
const order = [];
it = over(bad(() => ({
  get done() {
    order.push("done");
    return false;
  },
  get value() {
    order.push("value");
    return "v";
  },
})));
const r = it.next();
console.log(order.join(","), r.value, order.join(","));

// --- arrays and strings are walked; a generator running itself throws
console.log([...over([1, 2, 3])].join(""), [...over("héllo")].join("|"));
function* reentrant() {
  yield* me;
}
const me = reentrant();
try {
  me.next();
} catch (e) {
  console.log(e instanceof TypeError);
}
// A deep chain of delegation (a tree walk).
function* tree(n) {
  if (n === 0) return yield n;
  yield* tree(n - 1);
  yield n;
  yield* tree(n - 1);
}
let sum = 0;
let count = 0;
for (const v of tree(10)) {
  sum += v;
  count++;
}
console.log(count, sum);
