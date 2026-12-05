// @env: TSUN_HOST=1
// Typed host functions that throw, called from `CallH` sites (tsun-dev's `host`, TSUN_HOST=1): a
// function whose result is an `Err` (`host.sqrt`), and one that calls back into JS (`host.call`
// calls `globalThis.handler`), which throws through it, nested, caught inside and outside, and
// deep enough to end in the stack-overflow RangeError. Each throw is seen from the first call of
// its site (the generic call) and from the next ones (the fast entry); the stack an error gets
// is the same either way, and lists the JS frames only. Under node (--bless) `host` is a model in
// JS: the expected output.
const host = globalThis.host ?? {
  sqrtModel(x) {
    x = +x;
    if (x >= 0) return Math.sqrt(x);
    throw new RangeError(`sqrt of ${x}`);
  },
  sqrt: (x) => host.sqrtModel(x),
  callModel(x) {
    return +globalThis.handler(+x);
  },
  call: (x) => host.callModel(x),
  mul: (a, b) => +a * +b,
};
// The frames of an error's stack in this file, by function name: the model's own and the top
// level's are left out (node's file is the case's as `.mjs`, and node lists 10 frames unless told).
Error.stackTraceLimit = 50;
const MODEL = new Set(["sqrt", "call", "sqrtModel", "callModel"]);
const frames = (e) =>
  String(e.stack)
    .split("\n")
    .filter((l) => l.includes("host-throw."))
    .map((l) => l.trim().replace(/^at /, "").replace(/ \(.*$/, "").replace(/^(Object|globalThis|global)\./, ""))
    .filter((n) => !MODEL.has(n) && !n.includes("host-throw."))
    .join(" < ");
// An error thrown through a host function keeps the stack it had when the host took it (its
// frames below the host function's call): the innermost frame is what both have.
const inner = (e) => frames(e).split(" < ")[0];
function root(x) {
  return host.sqrt(x);
}
function outer(x) {
  return root(x) + 1;
}
for (let k = 0; k < 3; k++) {
  try {
    print(outer(k ? -k : 9));
  } catch (e) {
    print(e.name, e.message, e instanceof RangeError, "|", frames(e));
  }
}
// Not a leaf: back into JS, which throws through the host function.
globalThis.handler = function handler(x) {
  if (x < 0) throw new Error("neg " + x);
  if (x > 100) return host.call(x - 1000);
  return x * 10;
};
function viaHost(x) {
  return host.call(x);
}
for (const x of [3, -2, 7, 500, 0.5, -0.5]) {
  try {
    print(x, viaHost(x));
  } catch (e) {
    print(x, "caught", e.name, e.message, "|", inner(e));
  }
}
// Caught inside the callback: the host function goes on.
globalThis.handler = function handler(x) {
  try {
    return host.sqrt(x);
  } catch (e) {
    return -1;
  }
};
for (const x of [16, -16, 2]) print(viaHost(x));
// Nested: the callback calls the host function again, a few levels down, then throws from the
// bottom; every level's frames are released (the stats executors count them).
let depth = 0;
globalThis.handler = function handler(x) {
  depth++;
  if (x <= 0) throw new TypeError("bottom at " + depth);
  return host.call(x - 1) + 1;
};
for (let k = 0; k < 2; k++) {
  depth = 0;
  try {
    viaHost(5);
  } catch (e) {
    print(e.message, "|", inner(e));
  }
}
// Deep: until the stack runs out, a RangeError caught at the top, then the same site again.
globalThis.handler = function handler(x) {
  return host.call(x + 1);
};
for (let k = 0; k < 2; k++) {
  try {
    viaHost(0);
  } catch (e) {
    print(e.name);
  }
}
globalThis.handler = (x) => x + 0.5;
print(viaHost(1), host.mul(viaHost(2), 2));
