// @jit: readLoop, writeLoop, polyLoop, deep, typedGet
// Inherited getters and setters met by compiled code: entered as calls (`interp/jit.rs`,
// `accessor`), from a site's own cache and from the shared one, interpreted or compiled
// themselves; the guards that send them back to the generic path (the accessor replaced on the
// prototype, a data property shadowing it, a receiver of another shape, an accessor that is no
// closure); exceptions thrown inside them; results that are heap values; a recursion through a
// getter deep enough that compiled code hands its calls to the interpreter.
const check = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
let log = "";
class Node {
  id: number;
  _v: any;
  constructor(id: number) {
    this.id = id;
    this._v = 0;
  }
  get v(): any {
    return this._v;
  }
  set v(x: any) {
    this._v = x;
  }
  get label(): string {
    return "n" + this.id;
  }
  set scale(s: any) {
    const id: i32 = i32(this.id);
    if (typeof s === "number") {
      const k: f64 = f64(s);
      log = id + ":" + k;
    } else {
      log = id + ":" + typeof s;
    }
  }
  get typed(): number {
    const id: i32 = i32(this.id);
    return i32(id * 2);
  }
  set fails(x: any) {
    if (x > 2) throw new RangeError("too big " + x);
    this._v = x;
  }
  get broken(): any {
    throw new TypeError("no " + this.id);
  }
  // A setter's result is dropped.
  set returns(x: any) {
    return ["dropped", x] as any;
  }
}
const nodes: Node[] = [];
for (let i = 0; i < 4; i++) nodes.push(new Node(i));

function readLoop(xs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      const o = xs[i];
      o.v = r * 10 + i;
      o.scale = r === 1 ? "s" : 1.5 + i;
      o.returns = i;
      if (r === n - 1) out += o.v + "/" + o.label + "/" + log + " ";
    }
  }
  return out;
}
print(readLoop(nodes, 3));

// The accessors replaced on the prototype while a loop runs (the epoch), then shadowed by an own
// data property on one receiver (another shape).
function writeLoop(xs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      const o = xs[i];
      o.v = r;
      out += o.v + " ";
      if (r === 1 && i === 1) {
        Object.defineProperty(Node.prototype, "v", {
          get(this: any) {
            return "new:" + this._v;
          },
          set(this: any, x: any) {
            this._v = x * 100;
          },
          configurable: true,
        });
      }
      if (r === 2 && i === 2) Object.defineProperty(xs[3], "v", { value: "own", writable: true });
    }
  }
  return out;
}
print(writeLoop(nodes, 4));

// Receivers of several shapes at one site (the shared cache), one with an accessor that is a
// native function and one with a bound function as its getter.
class A {
  get w(): any {
    return "A";
  }
  set w(x: any) {
    log = "A=" + x;
  }
}
class B {
  q = 1;
  get w(): any {
    return "B";
  }
  set w(x: any) {
    log = "B=" + x;
  }
}
class C {
  r = 2;
  s = 3;
  get w(): any {
    return "C";
  }
  set w(x: any) {
    log = "C=" + x;
  }
}
const nat = Object.create(Object.defineProperty({}, "w", { get: Object.prototype.valueOf, set: Array.prototype.push, configurable: true }));
const bound = Object.create(
  Object.defineProperty({}, "w", {
    get: function (this: any) {
      return "bound:" + (this === undefined);
    }.bind(undefined),
    configurable: true,
  }),
);
function polyLoop(xs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      const o = xs[i];
      const w = o.w;
      if (r === n - 1) out += (typeof w === "object" ? "obj" : String(w)) + " ";
      if (o !== bound) {
        o.w = r;
        if (r === n - 1) out += log + " ";
      }
    }
  }
  return out;
}
print(check(() => polyLoop([new A(), new B(), new C(), new A()], 3)));
print(check(() => polyLoop([new A(), nat, bound, new C()], 2)));

// Exceptions inside an accessor called from compiled code: caught by the caller's handler, or
// by the caller's caller.
function throwing(xs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      try {
        xs[i].fails = r + i;
        out += "ok ";
      } catch (e: any) {
        out += e.name + ":" + e.message + " ";
      }
    }
  }
  return out;
}
print(throwing(nodes.slice(0, 2), 3));
function readBroken(xs: any[], n: i32): any {
  let out = "";
  for (let r: i32 = 0; r < n; r++) for (let i: i32 = 0; i < xs.length; i++) out += xs[i].broken;
  return out;
}
print(check(() => readBroken(nodes, 2)));

// A compiled getter (typed), entered from compiled code.
function typedGet(xs: any[], n: i32): number {
  let s = 0;
  for (let r: i32 = 0; r < n; r++) for (let i: i32 = 0; i < xs.length; i++) s += xs[i].typed;
  return s;
}
print(typedGet(nodes, 5));

// A recursion through a getter: deeper than compiled code's native stack lets it go, so the
// calls go on interpreted; and one deep enough for the stack-overflow RangeError.
class Chain {
  next: any;
  n: number;
  constructor(next: any, n: number) {
    this.next = next;
    this.n = n;
  }
  get depth(): number {
    return this.next === null ? 0 : deep(this.next) + 1;
  }
}
function deep(c: any): number {
  let d = 0;
  for (let i: i32 = 0; i < 1; i++) d = c.depth;
  return d;
}
let chain: any = null;
for (let i = 0; i < 1000; i++) chain = new Chain(chain, i);
print(deep(chain));
let longer: any = null;
for (let i = 0; i < 300000; i++) longer = new Chain(longer, i);
print(check(() => deep(longer)));
