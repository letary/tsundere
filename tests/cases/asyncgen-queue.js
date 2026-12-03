// Async generators: requests made while the generator runs or awaits wait in a queue and are
// served in order, each with its own promise; the order of their reactions against other
// promise chains (the ticks), and a generator that calls its own methods.

const out = (...xs) => console.log(...xs);
const show = (r) => `${r.value}:${r.done}`;

// --- many requests at once: served one by one, across awaits
async function* slow() {
  out("slow: start");
  await null;
  out("slow: after await");
  const a = yield "one";
  out("slow: a =", a);
  await Promise.resolve();
  const b = yield "two";
  out("slow: b =", b);
  return "three";
}
const s = slow();
s.next("x").then((r) => out("s1", show(r)));
s.next("A").then((r) => out("s2", show(r)));
s.next("B").then((r) => out("s3", show(r)));
s.next("C").then((r) => out("s4", show(r)));
s.throw("T").then(null, (e) => out("s5 rejects", e));
s.return("R").then((r) => out("s6", show(r)));
out("sync end of the requests");

// --- a throw and a return queued behind a next, while it awaits
async function* catcher() {
  try {
    await new Promise((r) => r());
    yield 1;
    yield 2;
  } catch (e) {
    out("catcher caught", e);
    yield "recovered";
  } finally {
    out("catcher finally");
  }
}
const c = catcher();
c.next().then((r) => out("c1", show(r)));
c.throw("err").then((r) => out("c2", show(r)));
c.return("bye").then((r) => out("c3", show(r)));
c.next().then((r) => out("c4", show(r)));

// --- ticks: the requests' promises against a plain chain
async function* ticker() {
  yield "t1";
  yield "t2";
}
const t = ticker();
Promise.resolve()
  .then(() => out("tick 1"))
  .then(() => out("tick 2"))
  .then(() => out("tick 3"))
  .then(() => out("tick 4"))
  .then(() => out("tick 5"));
t.next().then((r) => out("t next 1", show(r)));
t.next().then((r) => out("t next 2", show(r)));
t.return(Promise.resolve("ret")).then((r) => out("t return", show(r)));
t.next().then((r) => out("t next 3", show(r)));

// --- a generator that calls its own methods while it runs: those wait in the queue
let self;
async function* selfish() {
  const p = self.next("from inside");
  out("own next made, pending");
  const got = yield "outer";
  out("got", got);
  yield p.then((r) => "inner saw " + show(r));
}
self = selfish();
self.next().then((r) => out("selfish 1", show(r)));
self.next("second").then((r) => out("selfish 2", show(r)));
self.next().then((r) => out("selfish 3", show(r)));
