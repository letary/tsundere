// @jit: sub, scale, step
// A small function that makes an instance with typed fields (`NewStruct`) is compiled whatever its parameters say
// (`sub(a: Vec3, b: Vec3)`), so that typed code calls it directly. Its reads are plain property
// reads, cached: every receiver they can meet comes through them, in the middle of a loop that
// already ran them on instances with typed fields: a plain object of another shape, an object whose `x` is a
// getter, one whose prototype has it, a frozen instance (an ordinary shape), one whose field holds
// a string or a BigInt (an untyped object), a property deleted, a prototype changed; and the
// typed fields' conversions of what it is made of. A callee that throws leaves through the caller.
class Vec3 {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}
const check = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
function sub(a: Vec3, b: Vec3): Vec3 {
  return new Vec3(a.x - b.x, a.y - b.y, a.z - b.z);
}
function scale(a: Vec3, k: f64): Vec3 {
  return new Vec3(a.x * k, a.y * k, a.z * k);
}
const show = (v: any) => [v.x, v.y, v.z].join(",");
// The loop: `others[j]` takes each kind of receiver in turn after the instance ones.
function step(base: Vec3, others: any[], n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    for (let j: i32 = 0; j < others.length; j++) {
      const d: Vec3 = sub(base, others[j]);
      const e: Vec3 = scale(d, 0.5);
      s += f64(e.x + e.y * 2 + e.z * 3);
    }
  }
  return s;
}
const base = new Vec3(10, 20, 30);
const structs: any[] = [new Vec3(1, 2, 3), new Vec3(-1, 0.5, 2)];
print(step(base, structs, 1000));
class Getter {
  get x() {
    return 4;
  }
  y = 5;
  z = 6;
}
const proto = { x: 7, y: 8, z: 9 };
const inherits = Object.create(proto);
const frozen = Object.freeze(new Vec3(1, 1, 1));
const strings: any = { x: "3", y: "4", z: "x" };
const holey: any = { x: 1, y: 2, z: 3 };
delete holey.y;
const moved: any = { x: 1, y: 2, z: 3 };
Object.setPrototypeOf(moved, { w: 1 });
const kinds: any[] = [new Vec3(1, 2, 3), { x: 1, y: 2, z: 3 }, { z: 3, y: 2, x: 1 }, new Getter(), inherits, frozen, strings, holey, moved, new Vec3(2, 2, 2)];
print(step(base, kinds, 50));
// Each kind alone, after the loop made the sites polymorphic.
for (const k of kinds) print(show(sub(base, k)), show(scale(k, 2)));
// The instance converts what it is made of; the reads find the new shapes.
const made = sub(new Vec3("4" as any, true as any, null as any), new Vec3(1, 1, 1));
print(show(made), made instanceof Vec3);
// A receiver that throws: a getter, a BigInt (the read converts: the field is declared a
// number), a missing receiver.
const throwing: any = {
  get x(): number {
    throw new RangeError("no x");
  },
  y: 1,
  z: 1,
};
print(check(() => step(base, [new Vec3(1, 1, 1), throwing], 3)));
print(check(() => step(base, [{ x: 1n, y: 1, z: 1 }], 3)));
print(check(() => step(base, [new Vec3(1, 1, 1), null], 3)));
// A prototype that gets an accessor in the middle: the reads of `inherits` see it.
Object.defineProperty(proto, "y", { get: () => 100 });
print(step(base, [inherits, new Vec3(0, 0, 0)], 10), show(sub(base, inherits)));
print(step(base, structs, 1000));
