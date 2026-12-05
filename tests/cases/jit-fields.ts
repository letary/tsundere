// @engine: a struct's fields and a dense array's elements convert what is stored into them (docs/language.md, "Struct classes", "Dense arrays"), where node stores the value: the expected output is the interpreter's, which compiled code must give on every executor.
// @jit: sumX, scaleAll, pull, readM
// Struct fields in compiled code: the guarded reads and writes hit on the struct, and miss on every
// other receiver (a plain object with the same fields, another struct with the field in another
// slot, an array, an object whose field is a getter that counts and throws), where the code as
// written runs. Untyped writes of a struct's fields from compiled code (`SetPropNum`) convert as the
// struct's slots do. A getter that throws inside a compiled loop is caught in the same function and
// outside it.
class V implements Struct {
  x: f64;
  y: f64;
  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
}
class W implements Struct {
  k: i32;
  x: f64;
  constructor(k: number, x: number) {
    this.k = k;
    this.x = x;
  }
}
let reads = 0;
const getterObj = {
  get x() {
    reads++;
    if (reads === 3) throw new Error("third read");
    return reads * 10;
  },
  y: 1,
};
function sumX(vs: V[], n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    const v: V = vs[i];
    s += v.x * 2 + v.y;
  }
  return s;
}
const mixed: any[] = [new V(1, 2), { x: 3, y: 4 }, new W(7, 5), [6, 7], new V(0.5, -1), { y: 2 }];
print(sumX(mixed as V[], 5), sumX(mixed as V[], 6));
print(sumX([getterObj as any, getterObj as any] as V[], 2));
try {
  print(sumX([getterObj as any] as V[], 1));
} catch (e) {
  print("caught", (e as Error).message, reads);
}
function scaleAll(vs: V[], k: f64): number {
  let caught = 0;
  for (let i = 0; i < vs.length; i++) {
    const v: V = vs[i];
    try {
      v.x = v.x * k;
      v.y = v.y + 1;
    } catch (e) {
      caught++;
    }
  }
  return caught;
}
reads = 1;
const many: any[] = [new V(1, 1), { x: 2, y: 2 }, getterObj, new V(3, 3), Object.freeze({ x: 4, y: 4 })];
print(scaleAll(many as V[], 2), many[0].x, many[0].y, many[1].x, many[1].y, many[3].x, many[4].x, reads);
// Writes of untyped values into a struct's fields from compiled code: converted as its slots
// convert them (a string becomes a number, an i32 field truncates).
function pull(w: W, vals: any[]): number {
  let s = 0;
  for (let i: i32 = 0; i < vals.length; i++) {
    (w as any).k = vals[i];
    (w as any).x = vals[i];
    s += w.k + w.x;
  }
  return s;
}
const w = new W(0, 0);
print(pull(w, [1, 2.75, "3.5", -1.5, true, null]), w.k, w.x);
// A reference field (`m: f64[]`) read through `this` and its elements written.
class M implements Struct {
  m: f64[];
  constructor(n: number) {
    this.m = [];
    for (let i = 0; i < n; i++) this.m.push(i);
  }
  readM(): number {
    const a = this.m;
    return a[0] + a[1] * 2 + a[2] * 3;
  }
}
const m = new M(3);
print(m.readM(), m.readM.call({ m: [5, 6, 7] }), m.readM.call({ m: new Float32Array([1.5, 2.5, 3.5]) }), m.readM.call({ m: [1] }));
function nudge(vs: V[], d: f64): number {
  for (const v of vs) {
    v.x += d;
  }
  let s = 0;
  for (const v of vs) s += v.x;
  return s;
}
print(nudge([new V(1, 0), new V(2, 0)], 0.5), nudge([{ x: 1, y: 0 } as V, new V(1, 1)], 1));
