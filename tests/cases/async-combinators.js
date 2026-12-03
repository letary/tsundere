// Promise.all, allSettled, race and any: results, order, rejections, plain values and thenables
// among the elements, any iterable as the argument, and their place among other reactions.

const log = [];
const out = (...xs) => log.push(xs.join(" "));
const later = (v, ticks, fail) =>
  new Promise((resolve, reject) => {
    let p = Promise.resolve();
    for (let i = 0; i < ticks; i++) p = p.then(() => {});
    p.then(() => (fail ? reject(v) : resolve(v)));
  });
const show = (v) => JSON.stringify(v);

Promise.all([later("slow", 5), "plain", later("fast", 1), { then: (r) => r("thenable") }]).then((v) => out("all", show(v)));
Promise.all([]).then((v) => out("all of nothing", show(v), Array.isArray(v)));
Promise.all([later("ok", 2), later("bad", 1, true), later("worse", 3, true)]).then(
  () => out("not reached"),
  (r) => out("all rejected", r),
);
Promise.allSettled([later(1, 2), later("no", 1, true), 3]).then((v) => out("allSettled", show(v)));
Promise.race([later("slow", 4), later("fast", 1), later("failed", 2, true)]).then((v) => out("race", v));
Promise.race([later("slow", 4), later("failed first", 1, true)]).catch((r) => out("race rejected", r));
Promise.race([]).then(() => out("never"));
Promise.any([later("a", 3, true), later("b", 2), later("c", 1, true)]).then((v) => out("any", v));
Promise.any([later("x", 1, true), later("y", 2, true)]).catch((e) =>
  out("any rejected", e instanceof Error, e.name, e.message, show(e.errors)),
);
Promise.any([]).catch((e) => out("any of nothing", e.errors.length));

// Any iterable; an argument that is none rejects the result instead of throwing.
function* gen() {
  yield 1;
  yield later(2, 2);
  yield 3;
}
Promise.all(gen()).then((v) => out("from a generator", show(v)));
Promise.all("ab").then((v) => out("from a string", show(v)));
Promise.all(5).catch((e) => out("not iterable", e instanceof TypeError));
Promise.all({
  [Symbol.iterator]() {
    let i = 0;
    return {
      next() {
        if (++i === 2) throw new RangeError("next failed");
        return { done: false, value: i };
      },
    };
  },
}).catch((e) => out("iteration failed", e.message));

// In an async function.
async function sum(...ps) {
  let total = 0;
  for (const v of await Promise.all(ps)) total += v;
  return total;
}
sum(later(10, 3), 20, later(30, 1)).then((v) => out("sum", v));
(async () => {
  try {
    await Promise.all([later("fine", 1), later(new Error("inner"), 2, true)]);
  } catch (e) {
    out("await all threw", e.message);
  }
  const [a, b] = await Promise.all([later("A", 2), later("B", 1)]);
  out("destructured", a, b);
})();

let rounds = 0;
function finish() {
  if (++rounds < 40) return Promise.resolve().then(finish);
  for (const line of log) print(line);
}
finish();
