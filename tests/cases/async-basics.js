// Promises and async functions: the order in which reactions run, values and errors through
// chains, await in loops and try / catch / finally, thenables, async methods and arrows.

const log = [];
const out = (...xs) => log.push(xs.join(" "));

// --- order: synchronous code first, then the reactions in the order they were added
out("start");
Promise.resolve("a").then((v) => out("then", v));
new Promise((resolve) => {
  out("executor");
  resolve("b");
  resolve("ignored");
}).then((v) => out("then", v));
Promise.reject(new Error("r")).catch((e) => out("catch", e.message));
out("end of sync");

// --- chains: values, thrown errors, returned promises, pass-through, finally
Promise.resolve(1)
  .then((v) => v + 1)
  .then((v) => {
    throw new RangeError("at " + v);
  })
  .then(() => out("skipped"))
  .catch((e) => (out("chain caught", e.message), "recovered"))
  .finally(() => out("finally"))
  .then((v) => Promise.resolve(v + "!"))
  .then((v) => out("chain end", v));
Promise.reject("reason")
  .finally(() => out("finally keeps the rejection"))
  .then(null, (r) => out("still", r));
Promise.resolve("v").then("not a function").then((v) => out("passed through", v));

// --- async functions
async function plain() {
  return 7;
}
async function throws() {
  throw new TypeError("thrown inside");
}
async function waits(x) {
  out("waits: before", x);
  const y = await x;
  out("waits: after", y);
  const z = await Promise.resolve(y * 2);
  return z + 1;
}
const p = plain();
out(typeof p, p instanceof Promise, typeof p.then);
p.then((v) => out("plain", v));
throws().catch((e) => out("throws", e instanceof TypeError, e.message));
waits(5).then((v) => out("waits result", v));
out("after the calls");

// --- await in loops, try / catch / finally, a rejection thrown at the await
async function loop() {
  let sum = 0;
  for (const x of [1, 2, 3]) sum += await x;
  for (let i = 0; i < 3; i++) sum += await Promise.resolve(i * 10);
  return sum;
}
async function guarded(fail) {
  try {
    const v = await (fail ? Promise.reject(new Error("rejected")) : "fine");
    return "value " + v;
  } catch (e) {
    out("guarded caught", e.message);
    return "from catch";
  } finally {
    out("guarded finally", fail);
  }
}
loop().then((v) => out("loop", v));
guarded(false).then((v) => out("guarded", v));
guarded(true).then((v) => out("guarded", v));

// --- thenables, and a function that awaits another
const thenable = {
  then(resolve) {
    out("thenable.then called");
    resolve("from thenable");
  },
};
async function nested() {
  const a = await thenable;
  const b = await waits(1);
  return a + " / " + b;
}
nested().then((v) => out("nested", v));
Promise.resolve(thenable).then((v) => out("resolve(thenable)", v));
new Promise((resolve) => resolve(Promise.resolve("adopted"))).then((v) => out(v));

// --- arrows, methods, closures that live across awaits
const arrow = async (a, b = 2) => (await a) + b;
arrow(40).then((v) => out("arrow", v));
class Service {
  constructor(name) {
    this.name = name;
  }
  async greet(who) {
    const w = await who;
    return `${this.name} greets ${w}`;
  }
  static async make(name) {
    return new Service(await name);
  }
}
Service.make("svc")
  .then((s) => s.greet(Promise.resolve("you")))
  .then((v) => out(v));
const counter = (() => {
  let n = 0;
  return async () => {
    const before = n;
    await null;
    n += 1;
    return [before, n].join("->");
  };
})();
Promise.resolve()
  .then(() => counter())
  .then((v) => out("counter", v));
counter().then((v) => out("counter", v));

// --- errors of the API
for (const bad of [() => Promise(() => {}), () => new Promise(1), () => Promise.prototype.then.call({})]) {
  try {
    bad();
  } catch (e) {
    out("api", e instanceof TypeError);
  }
}
const self = new Promise((resolve) => Promise.resolve().then(() => resolve(self)));
self.catch((e) => out("cycle", e instanceof TypeError));

// Everything above has settled by the time these run.
let rounds = 0;
function finish() {
  if (++rounds < 30) return Promise.resolve().then(finish);
  for (const line of log) print(line);
}
finish();
