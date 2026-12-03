// A native function calls back into JS, which calls natives that call back again. Exceptions
// thrown inside callbacks pass through the native frames to a handler outside, or are caught
// inside and the native goes on; what the natives hold on the way (values collected so far, the
// arguments of a call) is released either way: the stats executors require every count to
// balance at the end.
// native -> JS -> native -> JS -> native
const deep = [1, 2].map((x) => [x, x + 1].map((y) => [y].map((z) => z * 10).join("")).join("+"));
print(deep, deep.length);
const tree = [1, [2, [3, [4, [5]]]], [[6]]];
function flat(t) {
  const out = [];
  t.forEach((x) => {
    if (typeof x === "number") out.push(x);
    else flat(x).forEach((y) => out.push(y));
  });
  return out;
}
print(flat(tree), flat(tree).filter((x) => x % 2).map((x) => [x]).join(";"));
// a native as the callback
print([4, 9, 16].map(Math.sqrt), [-1.5, 1.5].map(Math.abs), [[1, 2], [3]].map((a) => a.map(Math.sqrt).join("/")));
["a", "b"].forEach(print);
// an exception thrown in a callback, caught outside the native
function attempt(f) {
  try {
    return "ok " + f();
  } catch (e) {
    return "caught " + (e instanceof Error ? e.name + ": " + e.message : e);
  }
}
print(attempt(() => [1, 2, 3].map((x) => {
  if (x === 2) throw new Error("at " + x);
  return { x: x };
})));
const token = { id: 7 };
try {
  [1].forEach(() => {
    throw token;
  });
} catch (e) {
  print(e === token, e.id);
}
print(attempt(() => [1].map(() => {
  throw undefined;
})));
// through several native frames at once
print(attempt(() => [1].forEach(() => [2].map(() => [3].filter(() => {
  throw "deep";
})))));
// errors the VM and natives raise inside callbacks
let nothing = null;
print(attempt(() => [1].map(() => nothing.x)));
print(attempt(() => [[1]].map((a) => a.forEach(5))));
print(attempt(() => [1].map(() => undefinedFn())));
function undefinedFn() {
  return [1].map(7);
}
// caught inside the callback: the native goes on
const results = [1, 2, 3].map((x) => {
  try {
    if (x === 2) throw x;
    return x;
  } catch (e) {
    return -e;
  }
});
print(results);
const kept = [1, 2, 3, 4].filter((x) => {
  try {
    return [x].map((y) => {
      if (y % 2) throw "odd";
      return y;
    })[0];
  } catch (e) {
    return false;
  }
});
print(kept);
// finally blocks in callbacks run while the exception passes
const log = [];
try {
  [1, 2].forEach((x) => {
    try {
      [x].forEach((y) => {
        try {
          throw "inner " + y;
        } finally {
          log.push("f1");
        }
      });
    } finally {
      log.push("f2");
    }
  });
} catch (e) {
  log.push(e);
}
print(log);
// values a native collected before the exception, and the objects the callbacks made
let made = 0;
for (let round = 0; round < 300; round++) {
  try {
    [1, 2, 3, 4].map((x) => {
      made++;
      if (x === 3) throw { round: round, held: [x, { more: x }] };
      return { x: x, list: [x, x] };
    });
  } catch (e) {
    if (e.round !== round) print("wrong");
  }
}
print(made);
// a callback that keeps a value from outside and the native's arguments
const outside = { n: 1 };
const saved = [];
[outside, outside].forEach((o, i, arr) => saved.push(arr, o));
print(saved.length, saved[0] === saved[2], saved[1] === outside);
// a JS function the native calls returns objects that outlive the call
const pairs = [1, 2].map((x) => [x, { x: x }]);
print(pairs[1][1].x, pairs.length);
