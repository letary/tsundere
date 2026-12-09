// @jit: lenOf, sumField, pick, chainA, chainB, chainC, drive
// Directly called callees whose guards miss: a method of a class with typed fields given an object of another shape (its
// field reads take their slow path, which redoes the read generically), an element read of a
// typed array that is given a plain array, a holey one, a too short one. And a chain of compiled
// functions that call each other directly, each with a loop, so that the fuel executors stop
// compiled code inside every callee of the chain and the interpreter finishes each activation.
class V {
  x: f64 = 0;
  y: f64 = 0;
  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
  lenOf(): f64 {
    return Math.sqrt(this.x * this.x + this.y * this.y);
  }
}
function sumField(vs: any[], n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const v = vs[i % vs.length];
    s = s + f64(V.prototype.lenOf.call(v)) + f64(v.lenOf ? v.lenOf() : -1);
  }
  return s;
}
const mixed: any[] = [new V(3, 4), { x: 6, y: 8 }, { x: "5", y: 12, lenOf: V.prototype.lenOf }, new V(1, 1)];
print(sumField(mixed, 0), sumField(mixed, 4), sumField(mixed, 9));
function pick(a: Float64Array, i: i32) {
  return a[i];
}
function pickAll(arrays: any[], n: i32): string {
  const out: string[] = [];
  for (let j: i32 = 0; j < n; j++) {
    for (let k = 0; k < arrays.length; k++) out.push(String(pick(arrays[k], i32(j))));
  }
  return out.join(",");
}
const holey: any = [1.5, , 3.5];
print(pickAll([new Float64Array([0.5, 1.5]), [7, 8], holey, [9]], 3));
// A chain: each level loops, then calls the next directly.
function chainC(n: i32, k: f64): f64 {
  let s: f64 = k;
  for (let i: i32 = 0; i < n; i++) s = s * 0.5 + i;
  return s;
}
function chainB(n: i32, k: f64): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + chainC(i32(i % 7), k + i);
  return s;
}
function chainA(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + chainB(i32(i % 5), f64(i));
  return s;
}
function drive(n: i32): f64 {
  let t: f64 = 0;
  for (let r: i32 = 0; r < n; r++) t = t + chainA(i32(r * 3));
  return t;
}
print(drive(0), drive(4), drive(30));
