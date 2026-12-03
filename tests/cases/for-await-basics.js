// `for await`: over arrays of promises, async generators, objects with only `Symbol.iterator`,
// strings; `break`, `return`, `throw` and an outer `continue` out of the loop call `return()`
// and await it; a rejection in the loop; destructuring heads; the order of the steps.

const out = (...xs) => console.log(...xs);

function tracked(name, values, log) {
  return {
    [Symbol.asyncIterator]() {
      log.push(name + ": iterator");
      let i = 0;
      return {
        next() {
          log.push(name + ": next");
          return Promise.resolve(i < values.length ? { value: values[i++], done: false } : { value: "end", done: true });
        },
        return(v) {
          log.push(name + ": return(" + v + ")");
          return new Promise((r) => r({ done: true }));
        },
      };
    },
  };
}

(async () => {
  // --- what it iterates
  const xs = [];
  for await (const x of [Promise.resolve(1), 2, new Promise((r) => r(3))]) xs.push(x);
  async function* gen() {
    yield "g1";
    yield await Promise.resolve("g2");
  }
  for await (const x of gen()) xs.push(x);
  const syncOnly = {
    *[Symbol.iterator]() {
      yield Promise.resolve("s1");
      yield "s2";
    },
  };
  for await (const x of syncOnly) xs.push(x);
  for await (const c of "hé") xs.push(c);
  for await (const [k, v] of new Map([["a", Promise.resolve(1)]])) xs.push(k + v);
  out(xs.join(" "));

  // --- the steps, and closing
  const log = [];
  for await (const v of tracked("A", [1, 2, 3], log)) {
    log.push("body " + v);
    if (v === 2) break;
  }
  log.push("after break");
  out(log.join("; "));
  log.length = 0;
  async function early() {
    for await (const v of tracked("B", [1, 2], log)) {
      log.push("body " + v);
      return "returned " + v;
    }
  }
  log.push(await early());
  out(log.join("; "));
  log.length = 0;
  try {
    for await (const v of tracked("C", [1], log)) {
      log.push("body " + v);
      throw new Error("thrown in the body");
    }
  } catch (e) {
    log.push("caught " + e.message);
  }
  out(log.join("; "));
  log.length = 0;
  outer: for (const round of [1, 2]) {
    for await (const v of tracked("D" + round, [1, 2], log)) {
      log.push("body " + v);
      continue outer;
    }
  }
  out(log.join("; "));
  log.length = 0;
  // A loop that runs to its end does not call `return`.
  for await (const v of tracked("E", [1], log)) log.push("body " + v);
  out(log.join("; "));

  // --- rejections: of a value of a sync iterable, of `next`; neither closes the iterator
  log.length = 0;
  const closable = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next: () => ({ value: i++ === 0 ? "ok" : Promise.reject(new Error("value rejected")), done: false }),
        return: () => {
          log.push("sync return called");
          return {};
        },
      };
    },
  };
  try {
    for await (const v of closable) log.push("got " + v);
  } catch (e) {
    log.push("caught " + e.message);
  }
  out(log.join("; "));
  log.length = 0;
  const rejecting = {
    [Symbol.asyncIterator]() {
      return {
        next: () => Promise.reject("next rejected"),
        return: () => {
          log.push("not called");
          return {};
        },
      };
    },
  };
  try {
    for await (const v of rejecting) log.push("got " + v);
  } catch (e) {
    log.push("caught " + e);
  }
  out(log.join("; "));
  // A result that is no object, and a `return()` whose result is no object.
  try {
    for await (const v of { [Symbol.asyncIterator]: () => ({ next: () => 3 }) }) out("not reached", v);
  } catch (e) {
    out("not an object:", e instanceof TypeError);
  }
  try {
    for await (const v of { [Symbol.asyncIterator]: () => ({ next: () => ({ value: 1, done: false }), return: () => 4 }) }) break;
  } catch (e) {
    out("return result not an object:", e instanceof TypeError);
  }
  // A `return()` that rejects, on a break: the rejection is thrown; on a throw: ignored.
  const rejectingReturn = {
    [Symbol.asyncIterator]: () => ({ next: () => ({ value: 1, done: false }), return: () => Promise.reject("return rejected") }),
  };
  try {
    for await (const v of rejectingReturn) break;
  } catch (e) {
    out("break:", e);
  }
  try {
    for await (const v of rejectingReturn) throw "from the body";
  } catch (e) {
    out("throw:", e);
  }

  // --- heads: destructuring, a variable declared outside, closures per iteration
  let outside;
  const fns = [];
  for await ({ a: outside } of [{ a: 1 }, Promise.resolve({ a: 2 })]) fns.push(outside);
  for await (const [x, y = "d"] of [[1], [2, 3]]) fns.push(x + y);
  for await (let i of [1, 2, 3]) fns.push(() => i);
  out(fns.map((f) => (typeof f === "function" ? f() : f)).join(","));

  // --- not async iterable
  for (const bad of [undefined, null, 5, {}]) {
    try {
      for await (const v of bad) out(v);
    } catch (e) {
      out("not iterable:", e instanceof TypeError);
    }
  }
})();

// --- in an async generator, with yield inside the loop and return() from outside
async function* relay(source) {
  try {
    for await (const v of source) yield v * 10;
  } finally {
    out("relay finally");
  }
}
const log2 = [];
const r = relay(tracked("R", [1, 2, 3], log2));
r.next()
  .then((x) => out("relay", x.value))
  .then(() => r.return("stop"))
  .then((x) => out("relay return", x.value, x.done, log2.join("; ")));
