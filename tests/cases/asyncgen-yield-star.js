// `yield*` in an async generator: over async generators, async iterators and sync iterables
// (through the async-from-sync wrapper, which awaits the values), with `next` values, `throw`
// and `return` handed to the inner iterator, and its results awaited.

const out = (...xs) => console.log(...xs);
const show = (r) => `${r.value}:${r.done}`;

async function drain(it, sends = []) {
  const got = [];
  for (let i = 0; ; i++) {
    const r = await it.next(sends[i]);
    if (r.done) {
      got.push("=" + r.value);
      return got.join(" ");
    }
    got.push(r.value);
  }
}

(async () => {
  // --- an inner async generator: sent values, the return value
  async function* inner() {
    const a = yield "i1";
    const b = yield "i2";
    return "inner(" + a + "," + b + ")";
  }
  async function* outer() {
    const r = yield* inner();
    yield "outer saw " + r;
  }
  out("async inner:", await drain(outer(), [undefined, "A", "B"]));

  // --- sync iterables: arrays (of promises), strings, generators; the values are awaited
  async function* overSync() {
    yield* [1, Promise.resolve(2), 3];
    yield* "ab";
    const r = yield* (function* () {
      yield Promise.resolve("from a generator");
      return "sync return";
    })();
    yield r;
  }
  out("sync:", await drain(overSync()));

  // --- a hand-written async iterator: what it is called with, its results awaited
  const calls = [];
  const asyncIter = {
    [Symbol.asyncIterator]() {
      return this;
    },
    i: 0,
    next(...args) {
      calls.push("next(" + args.join(",") + ")");
      return this.i < 2 ? Promise.resolve({ value: "a" + this.i++, done: false }) : { value: "a-end", done: true };
    },
  };
  async function* overAsync() {
    const r = yield* asyncIter;
    yield "result " + r;
  }
  out("async iterator:", await drain(overAsync(), ["s0", "s1", "s2"]), calls.join(" "));
  // The inner result's value is not awaited when it comes from an async iterator.
  const unawaited = {
    [Symbol.asyncIterator]() {
      return this;
    },
    next: () => ({ value: Promise.resolve("p"), done: false }),
  };
  const ua = (async function* () {
    yield* unawaited;
  })();
  const first = await ua.next();
  out("value stays a promise:", first.value instanceof Promise, await first.value);

  // --- throw and return to the inner iterator
  const events = [];
  async function* guardedInner() {
    try {
      yield 1;
      yield 2;
    } catch (e) {
      events.push("inner caught " + e);
      yield "recovered";
    } finally {
      events.push("inner finally");
    }
  }
  async function* delegate(target) {
    try {
      return yield* target;
    } finally {
      events.push("outer finally");
    }
  }
  let it = delegate(guardedInner());
  out(show(await it.next()), show(await it.throw("X")), show(await it.next()), show(await it.next()), events.join("; "));
  events.length = 0;
  it = delegate(guardedInner());
  await it.next();
  out(show(await it.return(Promise.resolve("stopped"))), events.join("; "));

  // An inner iterator without `throw`: closed (its `return` awaited), then a TypeError.
  events.length = 0;
  const noThrow = {
    [Symbol.asyncIterator]() {
      return this;
    },
    next: () => ({ value: "n", done: false }),
    return() {
      events.push("closed");
      return Promise.resolve({});
    },
  };
  it = delegate(noThrow);
  await it.next();
  try {
    await it.throw("E");
  } catch (e) {
    out("no throw method:", e instanceof TypeError, events.join("; "));
  }
  // An inner iterator without `return`: the value is awaited and returned.
  events.length = 0;
  it = delegate({
    [Symbol.asyncIterator]() {
      return this;
    },
    next: () => ({ value: "n", done: false }),
  });
  await it.next();
  out("no return method:", show(await it.return(Promise.resolve("v"))), events.join("; "));
  // A sync inner iterator's throw and return, through the wrapper.
  events.length = 0;
  function* syncInner() {
    try {
      yield "s";
    } catch (e) {
      yield "sync caught " + e;
    } finally {
      events.push("sync finally");
    }
  }
  it = delegate(syncInner());
  await it.next();
  out("sync throw:", show(await it.throw("T")), show(await it.return("R")), events.join("; "));

  // --- rejections: a `next` that rejects, a result that is no object
  const rejecting = {
    [Symbol.asyncIterator]() {
      return this;
    },
    next: () => Promise.reject(new RangeError("next rejected")),
  };
  it = delegate(rejecting);
  try {
    await it.next();
  } catch (e) {
    out("rejected:", e.message, show(await it.next()));
  }
  it = delegate({
    [Symbol.asyncIterator]() {
      return this;
    },
    next: () => 7,
  });
  await it.next().then(null, (e) => out("not an object:", e instanceof TypeError));
  // A sync iterable of rejected promises: the rejection is thrown in the generator.
  async function* rejectsInside() {
    try {
      yield* [Promise.reject(new Error("rejected value"))];
    } catch (e) {
      yield "caught " + e.message;
    }
  }
  out("sync rejection:", await drain(rejectsInside()));
  // Not iterable at all.
  async function* notIterable() {
    yield* 5;
  }
  await notIterable().next().then(null, (e) => out("not iterable:", e instanceof TypeError));
})();
