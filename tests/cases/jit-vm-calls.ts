// @jit: methods, holders, counts, maps, odd, leaving, reenter
// Calls compiled code makes through the VM (`vmj::call`): a method's callee is known only where
// the call runs, so the VM's call enters its compiled code (`enter`: the usual call, with no
// links written while the callee's code runs, and the release of the window after its return),
// or a native's (`Map.prototype.get` read as its table, `quick`). Each way out of the usual call:
// a callee that throws (caught in the caller, and the error's frames), one that leaves its
// compiled code midway (a `catch`, a generator's first step), one whose arguments are fewer or
// more than its parameters, one that frees what the caller holds, a recursion through methods
// to the stack's end, a getter that runs code, a `Map` method replaced on the prototype or in a
// subclass, `get` called on what is no map, generators and async functions as callees.
// Compiled and interpreted; nothing leaks (the stats executors).
class Box {
  items: number[] | null = [1, 2, 3];
  k: f64 = 2;
  get twice(): number {
    return this.k * 2;
  }
  add(x: number): number {
    return x + this.k;
  }
  two(a: number, b: number): number {
    return a * 10 + (b === undefined ? 7 : b);
  }
  drop(): number {
    this.items = null;
    return 1;
  }
  fail(x: number): number {
    if (x === 3) throw new RangeError("three " + x);
    return x;
  }
  caught(x: number): number {
    try {
      if (x % 2 === 1) throw new Error("odd");
      return x;
    } catch {
      return -x;
    }
  }
  down(n: number): number {
    return n === 0 ? 0 : this.down(n - 1) + 1;
  }
  *gen(n: number) {
    for (let i = 0; i < n; i++) yield i * this.k;
  }
  async later(x: number): Promise<number> {
    return x + 1;
  }
}

function methods(n: i32): f64 {
  const b = new Box();
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s += f64(b.add(i)) + f64(b.twice);
    try {
      s += f64(b.fail(i));
    } catch (e) {
      s += 1000;
      print((e as Error).name, (e as Error).message);
    }
    s += f64(b.caught(i));
  }
  return s;
}
print(methods(6));

// What the caller read before the call (an array held only by the field the callee clears; a
// string held only by a local the callee's own frame replaces) is still alive after it.
function holders(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const b = new Box();
    const items = b.items!;
    const label = "box " + i;
    s += f64(b.drop()) + f64(items.length) + f64(items[2]) + f64(label.length);
    s += f64(b.items === null ? 1 : 0);
  }
  return s;
}
print(holders(5));

// Fewer arguments than parameters, more, and exactly as many.
function counts(n: i32): f64 {
  const b = new Box();
  let s: f64 = 0;
  const two = b.two as (...a: number[]) => number;
  for (let i: i32 = 0; i < n; i++) {
    s += f64(two.call(b, i)) + f64(b.two(i, 1)) + f64((b as any).two(i, 2, 3, 4));
    s += isNaN((b as any).add()) ? 1 : 0;
  }
  return s;
}
print(counts(4));

class Counted extends Map<number, number> {
  gets = 0;
  get(k: number): number | undefined {
    this.gets++;
    return super.get(k);
  }
}

function maps(n: i32, m: Map<number, number>): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const v = m.get(i % 3);
    s += v === undefined ? 0.5 : f64(v);
    s += m.has(i) ? 1 : 0;
  }
  return s;
}
const plain = new Map([[0, 10], [1, 20]]);
print(maps(6, plain));
print(maps(6, new Counted([[1, 5]])));
const sub = new Counted([[2, 9]]);
print(maps(4, sub), sub.gets);
const realGet = Map.prototype.get;
Map.prototype.get = function (this: Map<number, number>, k: number) {
  return realGet.call(this, k) === undefined ? 100 : 200;
};
print(maps(4, plain));
Map.prototype.get = realGet;
print(maps(4, plain));
function odd(n: i32): f64 {
  let s: f64 = 0;
  const get = Map.prototype.get;
  for (let i: i32 = 0; i < n; i++) {
    try {
      get.call({} as any, i);
    } catch (e) {
      s += 1;
      if (i === 0) print((e as Error).name);
    }
  }
  return s;
}
print(odd(3));

// Callees that leave their compiled code: a generator's first step, an async function, a
// recursion through methods deep enough to reach the end of the stack.
function leaving(n: i32): f64 {
  const b = new Box();
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    for (const v of b.gen(i)) s += f64(v);
    b.later(i).then((v) => {
      s += v;
    });
    s += f64(b.down(i * 10));
  }
  return s;
}
print(leaving(4));
let depth = 0;
try {
  depth = new Box().down(1e6);
} catch (e) {
  print("deep", (e as Error).name);
}
print(depth);

// A method that a compiled caller calls again after the callee was compiled for it.
function reenter(n: i32): f64 {
  const b = new Box();
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s += f64(b.add(i)) + f64(b.two(i, i));
  return s;
}
print(reenter(200));
Promise.resolve().then(() => print("jobs done"));
