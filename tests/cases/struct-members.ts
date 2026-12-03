// Wider predictions (ARCHITECTURE.md, "Dense arrays", "Member receivers"): an element of an array
// declared `Vec3[]` is predicted a Vec3, so `pos[i].x` is a guarded read; a field a class (struct
// or not) or an object type declares with a struct class or `f64[]` predicts what it holds, so
// `this.vel.x` and `this.m[0]` are too: the receiver is read in the region with no code run
// (`GetFieldV`, `GetElemV`) and misses where code would run. A getter on the path runs in the code
// as written, once; an object of another shape computes what the untyped text does.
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
class Body {
  pos: Vec3;
  vel: Vec3;
  m: f64[];
  constructor(p: Vec3, v: Vec3) {
    this.pos = p;
    this.vel = v;
    this.m = [0, 0, 0];
  }
  step(dt: number): void {
    const k: f64 = f64(dt);
    this.pos.x += this.vel.x * k;
    this.pos.y = this.pos.y + this.vel.y * k;
    this.m[0] = this.m[0] + this.pos.x * 2;
  }
  energy(): number {
    return this.vel.x * this.vel.x + this.vel.y * this.vel.y + this.m[0];
  }
}
interface Holder {
  body: Body;
  w: number;
}
type Pair = { a: Vec3; b: Vec3 };
function sumX(pos: Vec3[], n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += pos[i].x * 2 + pos[i].y;
  return s;
}
function hold(h: Holder): number {
  return h.body.pos.x * 3 + h.body.vel.y;
}
function dot(p: Pair): number {
  return p.a.x * p.b.x + p.a.y * p.b.y;
}
function scaleAll(pos: Vec3[], k: f64): void {
  for (let i = 0; i < pos.length; i++) pos[i].x = pos[i].x * k;
}
const pos: Vec3[] = [];
for (let i = 0; i < 5; i++) pos.push(new Vec3(i, i * 2, 0));
const b = new Body(new Vec3(1, 2, 3), new Vec3(0.5, 0.25, 0));
for (let k = 0; k < 2; k++) {
  print(sumX(pos, 5), sumX([{ x: 1, y: 2 }, { x: 3, y: 4 }] as any, 2), sumX([new Vec3(1, 1), , new Vec3(2, 2)] as any, 1));
  b.step(0.5);
  print(b.pos.x, b.pos.y, JSON.stringify(b.m), b.energy());
  print(hold({ body: b, w: 3 }), hold({ body: { pos: { x: "7" }, vel: { y: 1 } }, w: 2 } as any));
  print(dot({ a: new Vec3(1, 2), b: new Vec3(3, 4) }), dot({ a: { x: 1, y: 2 }, b: new Vec3(3, 4) } as any));
}
scaleAll(pos, 2);
scaleAll([{ x: 1 }] as any, 2);
print(pos.map((v) => v.x).join(","));
// A getter on the path runs once, where the code as written reads it.
let calls = 0;
const odd = {
  get vel() {
    calls++;
    return new Vec3(10, 20, 30);
  },
  pos: new Vec3(1, 1, 1),
  m: [1, 2, 3],
} as any;
Body.prototype.step.call(odd, 1);
print(calls, odd.pos.x, odd.pos.y, odd.m[0], Body.prototype.energy.call(odd), calls);
// A field replaced by an accessor on one instance: that instance misses, the others hit.
const c = new Body(new Vec3(2, 2, 2), new Vec3(1, 1, 1));
Object.defineProperty(c, "vel", { get: () => (calls++, new Vec3(3, 3, 3)) });
print(c.energy(), b.energy(), calls);
