// Deep recursion ends in a RangeError that a handler catches. The depth reached is not printed:
// node's limit differs. Every frame is released on the way out, the stack is usable again, and
// a recursion with a handler or a finally at every level unwinds through all of them.
let depth = 0;
function down(o) {
  depth++;
  return down({ prev: o }) + 1;
}
try {
  down(null);
} catch (e) {
  print(e.name, e instanceof RangeError, e instanceof Error, e.message, depth > 1000);
}
function fact(n) {
  return n <= 1 ? 1 : n * fact(n - 1);
}
print(fact(10));
function guarded(n) {
  try {
    return guarded(n + 1);
  } catch (e) {
    return n;
  }
}
print(guarded(0) > 1000);
let fins = 0;
function withFinally(n) {
  try {
    return withFinally(n + 1);
  } finally {
    fins++;
  }
}
try {
  withFinally(0);
} catch (e) {
  print(e.name, fins > 1000);
}
// mutual recursion through a method and a closure
const o = {
  ping: function (n) {
    return pong(n + 1);
  },
};
const pong = (n) => o.ping(n + 1);
try {
  o.ping(0);
} catch (e) {
  print(e.name);
}
print(fact(5));
