// @jit: viaModule, typedNew
// `new C(...)` of a struct class whose constructor, on the path the call's constant arguments
// choose, only stores its parameters into its fields (`NewStruct`, `fresh.rs`): no call, the
// instance made with its fields given. What a program computes is JS's: the instance's prototype,
// its fields and their order, the array a reference field takes (the same object, not a copy), a
// number field given a number, and every other path as written: the constructor's other branches,
// a number field given no number (compared with the same `new` through `Reflect.construct`, which
// always runs the constructor: the conversions and their `valueOf` order are the struct's own),
// fewer arguments than a store takes, a class whose instances get more than their fields (an
// initialiser), a class with no constructor, `new.target` read on another path, a throw after it;
// compiled and interpreted.
class M implements Struct {
  m: f64[];
  constructor(src?: number[], own?: boolean) {
    if (own) { this.m = src as f64[]; return; }
    const s: ArrayLike<number> = src === undefined ? [1, 0, 0, 1] : src;
    this.m = [s[0], s[1], s[2], s[3]];
  }
  scaled(k: f64): M {
    const a = this.m;
    return new M([a[0] * k, a[1] * k, a[2] * k, a[3] * k], true);
  }
  same(): M { return new M(this.m, !0); }
}
const fromArray = (m: f64[]): M => new M(m, true);

class P implements Struct {
  x: f64;
  y: f64;
  tag: f64[];
  constructor(x: number, y: number, tag: number[]) { this.y = y; this.x = x; this.tag = tag as f64[]; }
  sum(): f64 { return this.x + this.y; }
}

class Q implements Struct {
  a: f64;
  b: i32;
}

class R implements Struct {
  a: f64;
  b: f64 = 7;
  constructor(a: number) { this.a = a; }
}

class N implements Struct {
  v: f64;
  constructor(v: number, log?: boolean) {
    if (log) print("ctor ran", typeof new.target);
    this.v = v;
  }
}

function viaInner(a: M, k: f64): M {
  return a.scaled(k).scaled(k);
}
function viaModule(k: f64): M {
  return fromArray([k, k + 1, k + 2, k + 3]);
}
function typedNew(n: f64): f64 {
  let s: f64 = 0;
  for (let i = 0; i < 40; i++) {
    const p = new P(n + i, n - i, [i]);
    s = s + p.sum() + p.tag[0];
  }
  return s;
}

let m = new M([1, 2, 3, 4], true);
for (let i = 0; i < 30; i++) m = viaInner(m, 1.01);
print(m.m.map((x) => x.toFixed(4)).join(","), m instanceof M, Object.getPrototypeOf(m) === M.prototype, Object.keys(m).join(","));
const arr = [5, 6, 7, 8];
const shared = new M(arr, true);
print(shared.m === arr, shared.same().m === arr, shared.same() !== shared);
let v = viaModule(0);
for (let i = 0; i < 30; i++) v = viaModule(v.m[1]);
print(v.m.join(","), v.m.length, Array.isArray(v.m));
// The other paths as written.
print(new M([1, 2, 3, 4]).m.join(","), new M([1, 2, 3, 4], false).m.join(","), new M().m.join(","));
const p = new P(1, 2, [3]);
print(p.x, p.y, p.tag.join(","), Object.keys(p).join(","), p instanceof P, typedNew(0.5));
// A number field given no number: the constructor's stores, as the same `new` through the generic path.
const l1: string[] = [];
const l2: string[] = [];
const num = (log: string[], name: string, r: number) => ({ valueOf() { log.push(name); return r; } });
const d1 = new P(num(l1, "x", 10) as any, num(l1, "y", 20) as any, [1]);
const d2 = Reflect.construct(P, [num(l2, "x", 10), num(l2, "y", 20), [1]]) as P;
print(l1.join(",") === l2.join(","), String(d1.x) === String(d2.x), String(d1.y) === String(d2.y), l1.length === l2.length);
const s1 = new P("3" as any, null as any, [2]);
const s2 = Reflect.construct(P, ["3", null, [2]]) as P;
print(String(s1.x) === String(s2.x), String(s1.y) === String(s2.y), String(s1.sum()) === String(s2.sum()));
// Fewer arguments than a store takes: the constructor runs (the missing one undefined).
const short = new (P as any)(4);
print(short.x, isNaN(Number(short.y)), typeof short.tag);
// No constructor; more than the fields; `new.target` read on another path.
const q = new Q();
print(Object.keys(q).join(","), q instanceof Q);
const r = new R(3);
print(r.a, r.b);
print(new N(5).v, new N(6, true).v);
// A struct made in a loop many times, kept: each one its own.
const kept: M[] = [];
for (let i = 0; i < 100; i++) kept.push(fromArray([i, i, i, i]));
print(kept[0].m[0], kept[99].m[3], kept[50] !== kept[51], kept[7].m !== kept[8].m);
// A throw after it: the instance made on the way is nobody's.
function thrower(x: number): M {
  const made = new M([x, x, x, x], true);
  if (x > 1) throw new Error("bad " + made.m[0]);
  return made;
}
try { thrower(2); } catch (e) { print((e as Error).message); }
print(thrower(1).m.join(","));
