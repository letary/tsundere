// An exception crosses call frames: every frame between the throw and the handler returns, and
// what those frames held is released (the stats executors require `0 live` at the end), also
// temporaries an expression had built when the exception came (call windows, the parts of an
// object or array literal, of a template).
function depth(n, o) {
  const local = { n: n, held: o, arr: [o, { more: n }] };
  if (n === 0) throw { from: "bottom", local: local.n };
  return depth(n - 1, local) + 1;
}
try {
  depth(20, { root: true });
} catch (e) {
  print(e.from, e.local);
}
// a handler in the middle: the frames below it go, it and the ones above go on
function middle(n) {
  try {
    return depth(n, [n]);
  } catch (e) {
    return "middle caught at " + e.local;
  }
}
function top(n) {
  const keep = { v: n };
  return middle(n) + " / " + keep.v;
}
print(top(5));
// many throws through many frames: nothing accumulates
let caught = 0;
for (let i = 0; i < 2000; i++) {
  try {
    depth(i % 30, { i: i });
  } catch (e) {
    caught++;
  }
}
print(caught);
// through a method, a callback and an arrow
const obj = {
  items: [1, 2, 3, 4],
  each: function (f) {
    for (let i = 0; i < this.items.length; i++) f(this.items[i]);
  },
};
let seen = 0;
try {
  obj.each((x) => {
    seen += x;
    if (x === 3) throw new Error("stop at " + x);
  });
} catch (e) {
  print(e.message, seen);
}
// a native function's error crosses JS frames too
const push = [].push;
function viaNative(f) {
  return f(1);
}
function outerNative() {
  const held = [{ a: 1 }];
  return viaNative(push) + held.length;
}
try {
  outerNative();
} catch (e) {
  print(e.name, e.message);
}
// the frame that catches keeps its own locals
function keeper() {
  const mine = [1, 2, 3];
  let sum = 0;
  try {
    sum = mine[0] + depth(3, mine);
  } catch (e) {
    sum = mine.length * 100 + e.local;
  }
  return sum;
}
print(keeper());
// temporaries abandoned in the middle of an expression
function thrower(x) {
  throw x;
}
let abandoned = 0;
for (let i = 0; i < 300; i++) {
  try {
    const o = { a: { big: [i] }, b: thrower(i), c: { more: 1 } };
    print("never", o);
  } catch (e) {
    abandoned += e;
  }
  try {
    const arr = [{ x: i }, [i, [i]], thrower(1)];
    print("never", arr);
  } catch (e) {
    abandoned += e;
  }
  try {
    print(`${[i]}${{ k: i }}${thrower(2)}`);
  } catch (e) {
    abandoned += e;
  }
  try {
    depth(2, { a: i }) + thrower(3) + depth(1, [i]);
  } catch (e) {
    abandoned += 1;
  }
}
print(abandoned);
// recursion that catches at every other level and rethrows a wrapper
function wrap(n) {
  if (n === 0) throw { level: 0 };
  try {
    return wrap(n - 1);
  } catch (e) {
    if (n % 2 === 0) throw { level: n, inner: e };
    throw e;
  }
}
try {
  wrap(7);
} catch (e) {
  print(e.level, e.inner.level, e.inner.inner.level, e.inner.inner.inner.level);
}
