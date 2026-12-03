// A gate of an element, `f64(a[i])` / `i32(a[i])`, is one instruction (`GetNumF`, `GetNumW`) that
// means `+a[i]` / `a[i] | 0` whatever `a` is: a number of an array without holes or of a typed
// array read at once, anything else the generic read and the gate's conversion (a getter, a proxy,
// a string, a hole, an index past the end). The bulk paths of `TypedArray.prototype.set`, `from`
// and `of` (numbers written at once, anything else one by one, converted). A struct class's field
// declared with a struct class or `f64[]` is a reference: any value, never converted.
function getF(a: any, i: number): f64 {
  return f64(a[i]);
}
function getW(a: any, i: number): i32 {
  return i32(a[i]);
}
function first(a: any): f64 {
  return f64(a[0]) + f64(a[1]) * 2;
}
let got = 0;
const getter = { get 0() { got++; return "5"; }, 1: 2 };
const prox = new Proxy([3, 4], { get: (t, k) => (got++, Reflect.get(t, k)) });
const sources: any[] = [[1.5, 2], new Float32Array([1.25, 2]), new Uint8Array([200, 7]), new Int8Array([-3, 9]), ["7", "x"], [, 3], [true, null], getter, prox, { 0: 4, 1: 5 }, "89", 12];
for (const s of sources) print(getF(s, 0), getF(s, 1), getF(s, 5), getW(s, 0), getW(s, 1), getW(s, -1), first(s));
print(got, getW([2 ** 31 + 5.5], 0), getW(new Float64Array([-(2 ** 32) - 1.5]), 0), getF([1, 2], 1.5));
// The bulk paths: numbers at once; anything else one by one, converted (a valueOf runs).
const t = new Float32Array(4);
t.set([1, 2.5]);
t.set([3, "4", { valueOf: () => 5 }] as any, 1);
print(Array.from(t).join(), Array.from(Float32Array.from([1, 2, 1e40])).join(), Array.from(Uint8ClampedArray.from([300, -1, 1.5, "2"] as any)).join());
print(Array.from(Int16Array.of(70000, 1.9, -1)).join(), Array.from(Float64Array.from([1, 2], (x) => x * 3)).join());
try {
  t.set([1, 2, 3], 2);
} catch (e) {
  print(e.constructor.name, e.message);
}
const dense: f64[] = [9, 8, 7];
const u = new Uint8Array(3);
u.set(dense);
print(Array.from(u).join(), Array.from(Int32Array.from(dense)).join());
// A struct's references.
class Vec3 implements Struct {
  x: f64;
  y: f64;
  z: f64;
  constructor(x = 0, y = 0, z = 0) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}
class Particle implements Struct {
  pos: Vec3;
  m: f64[];
  life: f64;
  constructor(p: Vec3) {
    this.pos = p;
    this.m = [1, 2];
    this.life = 1;
  }
  step(): number {
    this.pos.x = this.pos.x + 0.5;
    this.m[0] = this.m[0] + this.pos.x;
    return this.pos.x * 2 + this.m[1] + this.life;
  }
}
const ps: Particle[] = [new Particle(new Vec3(1)), new Particle(new Vec3(2))];
let sum = 0;
for (let k = 0; k < 3; k++) for (const p of ps) sum += p.step();
const odd: any = new Particle({ x: "3" } as any);
print(sum, JSON.stringify(ps[0]), Object.keys(ps[1]).join(), odd.step(), typeof odd.pos.x, JSON.stringify(new Particle(undefined as any)));
