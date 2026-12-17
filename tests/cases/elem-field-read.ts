// A number field of a predicted class instance read off an array's element in a converting
// context, `a[i].x` and `a[0].x`: one instruction (`GetElemFN`, `GetElemFNI`,
// crates/core/src/interp/fields.rs), whose slow path is the element's read and then the field's,
// as `GetElem` and `GetFieldNF` / `GetFieldNW` do them, in that order. Each receiver here gives the
// untyped text's result: class instances, a subclass, an object of another shape, a field's value
// to convert; null, undefined, a hole, an index out of range, negative, fractional, a string, an
// object; a getter on the element and on an index of Array.prototype; a proxy as the
// array and as the element; a typed array, a string; an element its own getter frees, an array
// changed inside the getter; the field deleted, made an accessor; an `i32` field; errors. And
// the same of a field declared `number` (a hint, no layout: `GetPropN`'s read), whose slot may
// hold anything.
type f64 = number;
type i32 = number;

class P {
  x: f64 = 0;
  n: i32 = 0;
  constructor(x: f64, n: i32) {
    this.x = x;
    this.n = n;
  }
}
class Q extends P {
  z: f64 = 9;
}

class H {
  x: number;
  constructor(x: number) {
    this.x = x;
  }
}
function hx(a: H[], i: number): f64 {
  let s: f64 = 1;
  s *= a[i].x;
  return s;
}
function h1(a: H[]): f64 {
  let s: f64 = 1;
  s *= a[1].x;
  return s;
}
function rx(a: P[], i: number): f64 {
  let s: f64 = 1;
  s *= a[i].x;
  return s;
}
function r0(a: P[]): f64 {
  let s: f64 = 1;
  s *= a[0].x;
  return s;
}
function r3(a: P[]): f64 {
  let s: f64 = 1;
  s *= a[3].x;
  return s;
}
function rn(a: P[], i: number): f64 {
  let s: f64 = 1;
  s *= a[i].n;
  return s;
}
function rn0(a: P[]): f64 {
  let s: f64 = 1;
  s *= a[0].n;
  return s;
}
// The array, then the key, as written: a key that assigns the array reads the old one.
function swap(a: P[], b: P[]): f64 {
  let s: f64 = 1;
  s *= a[(a = b).length - 1].x;
  return s + a[0].x;
}

const log: string[] = [];
const show = (f: () => number): string => {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).constructor.name + ": " + (e as Error).message;
  }
};

const ps: P[] = [new P(1.5, 1), new P(2.5, 2), new P(3.5, 3), new P(4.5, 4)];
print("instances", rx(ps, 0), rx(ps, 3), r0(ps), r3(ps), rn(ps, 1), rn0(ps));
let total = 0;
for (let k = 0; k < 300; k++) total += rx(ps, k & 3) + rn(ps, k & 3) + r0(ps);
print("loop", total);
print("subclass", rx([new Q(5, 6)], 0), rn([new P(0, 0), new Q(7, 8)], 1), r0([new Q(-1, 2)]));
print("swap", swap(ps, [new P(10, 0), new P(20, 0)]));

const any = (x: unknown): P[] => x as P[];
print("other shape", rx(any([{ x: 7 }]), 0), rx(any([{ y: 1, x: 8 }]), 0), rn(any([{ n: 2.5 }]), 0), r0(any([{ n: 1, x: -3 }])));
print("converted", rx(any([{ x: "8" }]), 0), rx(any([{ x: undefined }]), 0), rx(any([{}]), 0), rn(any([{ n: null }]), 0), rx(any([{ x: [5] }]), 0));
print(
  "valueOf",
  rx(any([{ x: { valueOf: () => (log.push("valueOf"), 11) } }]), 0),
  show(() => rx(any([{ x: { valueOf: () => { throw new RangeError("from valueOf"); } } }]), 0)),
  show(() => rx(any([{ x: 1n }]), 0)).split(":")[0],
);
print("log", log.splice(0).join(","));

print("null", show(() => rx(any([null]), 0)), show(() => r0(any([null]))), show(() => rn(any([null]), 0)));
print("undefined", show(() => rx(any([undefined]), 0)), show(() => rn0(any([undefined]))));
const holey = any([new P(1, 1), , new P(3, 3)]);
print("hole", show(() => rx(holey, 1)), rx(holey, 2), show(() => r3(holey)));
print("out of range", show(() => rx(ps, 4)), show(() => rx(ps, 1e9)), show(() => r3(ps.slice(0, 2))), show(() => r0([])));
print("negative", show(() => rx(ps, -1)), show(() => rx(ps, -0)));
const extra = any([new P(1, 1), new P(2, 2)]);
(extra as any)[-1] = new P(-7, 0);
(extra as any)["0.5"] = new P(0.5, 0);
(extra as any)["x"] = new P(99, 0);
print("negative key", rx(extra, -1), "fractional", rx(extra, 0.5), show(() => rx(ps, 1.5)), "double", rx(ps, 2.0), rx(ps, 6 / 2));
print("string key", rx(ps, "2" as any), show(() => rx(ps, "02" as any)), rx(extra, "x" as any), show(() => rx(ps, "length" as any)));
const keyObj = { toString: () => (log.push("toString"), "x") };
print("object key", rx(extra, keyObj as any), log.splice(0).join(","));
print("nullish key", show(() => rx(ps, undefined as any)), show(() => rx(ps, null as any)));
print("receiver null", show(() => rx(null as any, 0)), show(() => r0(undefined as any)));

const getterElem = { get x() { log.push("get x"); return 21; }, get n() { log.push("get n"); return 22; } };
print("element getter", rx(any([getterElem]), 0), rn0(any([getterElem])), log.splice(0).join(","));
Object.defineProperty(Array.prototype, 5, { get() { log.push("proto 5"); return new P(55, 56); }, configurable: true });
const short = any([new P(1, 1)]);
print("prototype getter", rx(short, 5), rn(short, 5), show(() => rx(short, 6)), log.splice(0).join(","));
const gap = any([new P(1, 1), , , , , , new P(6, 6)]);
print("prototype getter in a hole", rx(gap, 5), rx(gap, 6), log.splice(0).join(","));
delete (Array.prototype as any)[5];

const arrProxy = new Proxy(ps, { get(t, k, r) { log.push("trap " + String(k)); return Reflect.get(t, k, r); } });
print("proxy array", rx(arrProxy, 1), r0(arrProxy), log.splice(0).join(","));
const elemProxy = new Proxy(new P(41, 42), { get(t, k, r) { log.push("trap " + String(k)); return Reflect.get(t, k, r); } });
print("proxy element", rx(any([elemProxy]), 0), rn0(any([elemProxy])), log.splice(0).join(","));

print("typed array", rx(any(new Float64Array([1, 2])), 0), r0(any(new Int32Array([3]))), show(() => rx(any(new Float64Array(1)), 3)));
print("string", rx(any("ab"), 0), r0(any("c")), show(() => r0(any(""))));
print("primitive elements", rx(any([5]), 0), rx(any([true]), 0), rx(any(["s"]), 0), rx(any([Symbol("q")]), 0));

// An element its own getter takes out of the array: it stays alive while the getter runs, and
// what the getter reads of it after is still there.
const freed: any[] = [];
freed.push({
  y: 40,
  get x() {
    freed.length = 0;
    freed.push(null);
    log.push("freed");
    return this.y + 1;
  },
});
print("freed by its getter", rx(freed, 0), freed.length, freed[0], log.splice(0).join(","));
// The array grows (its elements move) and shrinks inside the getter.
const moving: any[] = [];
moving.push({
  get x() {
    for (let k = 0; k < 100; k++) moving.push(new P(k, k));
    moving.splice(0, 50);
    return 61;
  },
});
print("array changed by the getter", rx(moving, 0), moving.length, rx(moving, 1));

const deleted = new P(70, 71);
delete (deleted as any).x;
print("field deleted", rx([deleted], 0), rn([deleted], 0));
const accessor = new P(80, 81);
Object.defineProperty(accessor, "x", { get() { return 82; } });
Object.defineProperty(accessor, "n", { get() { log.push("n read"); return 83; } });
print("field made an accessor", rx([accessor], 0), rn0([accessor]), log.splice(0).join(","));

const hs = [new H(1.25), new H(2), new H(3.5)];
let htotal = 0;
for (let k = 0; k < 300; k++) htotal += hx(hs, k % 3) + h1(hs);
print("number hint", hx(hs, 0), h1(hs), htotal);
const odd = (v: unknown): H => new H(v as number);
print(
  "number hint, other values",
  hx([odd("4")], 0),
  hx([odd(undefined)], 0),
  hx([odd(null)], 0),
  h1([hs[0], odd({ valueOf: () => (log.push("valueOf"), 6) })]),
  show(() => hx([odd(2n)], 0)).split(":")[0],
  hx(any([{ x: 7 }]), 0),
  log.splice(0).join(","),
);
print("number hint, missing", show(() => hx(hs, 3)), show(() => h1(any([hs[0]]))), show(() => hx(any([null]), 0)));
const hget = { get x() { log.push("get"); return 9; } };
print("number hint, getter", hx(any([hget]), 0), h1(any([hs[0], hget])), log.splice(0).join(","));
const hdel = new H(5);
delete (hdel as any).x;
print("number hint, deleted", hx([hdel], 0), hx(hs, 2));

// The same sites, all of it again: their caches now hold other shapes.
print("again", rx(ps, 0), r0(ps), rn(ps, 2), rx(any([{ x: 7 }]), 0), show(() => rx(any([null]), 0)), rx(holey, 2), hx(hs, 1), h1(hs));
