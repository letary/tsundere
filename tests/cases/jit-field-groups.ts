// @jit: len2, dot, move, across, sum
// The typed field accesses of one value are a group: the first proves the value an instance with typed fields that
// holds every field the group reads or writes, the others read their slot untested
// (crates/jit/src/plan/fields.rs). What a group must survive: a receiver that is no such instance (a
// plain object, an array, a number, undefined: compiled code leaves at the group's first access
// and the interpreter runs the function as written), two classes with typed fields through one function, a
// instance that code between two accesses moves to an ordinary shape (frozen, a WeakMap's key) and
// whose field then holds a string, a write through the group, a value copied to another register.
class Vec3 {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
  len2(): f64 {
    return this.x * this.x + this.y * this.y + this.z * this.z;
  }
}
class Quat {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  w: f64 = 0;
  constructor(x: number, y: number, z: number, w: number) {
    this.x = x;
    this.y = y;
    this.z = z;
    this.w = w;
  }
}
class Cell {
  n: i32 = 0;
  k: i32 = 0;
  constructor(n: number, k: number) {
    this.n = n;
    this.k = k;
  }
}
const check = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
function dot(a: Vec3, b: Vec3): number {
  return a.x * b.x + a.y * b.y + a.z * b.z;
}
// A write, then reads of what was written, of one value; an int32 group beside it.
function move(p: Vec3, c: Cell, dt: f64): number {
  p.x = p.x + dt;
  p.y = p.y + dt * 2;
  p.z = p.z + dt * 3;
  c.n = c.n + 1;
  c.k = c.k + c.n;
  return p.x + p.y + p.z + c.n + c.k;
}
// One function, values of two classes: the group's proof is per shape.
function mixed(v: Vec3 | Quat): number {
  return v.x + v.y + v.z;
}
// Code between two accesses of one value: the group ends at the call, and the access after it
// proves again (or reads as written when the object is no such instance any more).
function across(v: Vec3, f: (v: any) => void): number {
  const a = v.x + v.y;
  f(v);
  return a + v.x + v.z;
}
function sum(list: Vec3[], n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    const v = list[i % list.length];
    s += v.x * 2 + v.y * 3 + v.z * 5;
  }
  return s;
}
const a = new Vec3(1, 2, 3), b = new Vec3(4, 5, 6), q = new Quat(1, 2, 3, 4), c = new Cell(7, 8);
for (let i = 0; i < 4; i++) {
  console.log(a.len2(), dot(a, b), move(a, c, 0.5), mixed(a), mixed(q), across(b, () => {}));
}
// Receivers that are no such instance, in the middle of the calls on instances with typed fields.
const plain: any = { x: 1, y: 2, z: 3 };
const getter: any = { get x() { return 10; }, y: 20, z: 30 };
const texts: any = { x: "1", y: "2", z: "3" };
const others: any[] = [plain, getter, texts, [1, 2, 3], 5, "ab", null, undefined, Object.freeze(new Vec3(7, 8, 9))];
for (const o of others) {
  console.log(check(() => dot(a, o)), check(() => dot(o, a)), check(() => mixed(o)), check(() => Vec3.prototype.len2.call(o)));
  console.log(check(() => dot(a, b)), check(() => mixed(q)));
}
console.log(check(() => move(plain, c, 1)), plain.x, plain.y, plain.z);
console.log(check(() => move(a, plain, 1)));
// An instance with typed fields that leaves its shape between two accesses of one function.
const keys = new WeakMap<object, number>();
const moved = new Vec3(1, 2, 3);
console.log(across(moved, (v) => { keys.set(v, 1); v.x = "40"; v.z = "2"; }));
console.log(across(moved, () => {}), typeof (moved as any).x, mixed(moved), dot(moved, a), dot(a, moved));
const frozen = new Vec3(1, 2, 3);
console.log(across(frozen, (v) => { Object.freeze(v); }), check(() => move(frozen, c, 1)), frozen.x);
console.log(across(b, (v) => { v.x = 100; }), b.x);
// A loop over an array's elements: a group per iteration, and elements of every kind.
const list: any[] = [a, b, new Vec3(0.5, 0.25, 0.125)];
console.log(sum(list, 3000));
list.push(plain, moved, frozen, getter);
console.log(sum(list, 7000));
console.log(check(() => sum([a, null as any], 10)));
