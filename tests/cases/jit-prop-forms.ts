// @jit: readAll, writeAll
// The property reads and writes compiled code makes inline, by the form their site has: an own
// inline slot, a slot up the prototype chain (proved by the epoch too), an own slot of the overflow
// array, a struct's converting store; and every way a site leaves those for the VM, in the middle
// of a loop: a receiver of another shape (the site goes polymorphic), a primitive, an array's
// length, a getter and a setter (own and inherited), a prototype changed under a cached read, an
// object frozen under a cached write, a property deleted, null.
const check = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
class Base {
  k = 1;
  m(): number {
    return 2;
  }
}
const proto: any = { p: 10 };
function readAll(xs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      const o = xs[i];
      // own (k), inherited (p, m), many own (z9: past the inline slots), length.
      const s = [o.k, o.p, typeof o.m, o.z9, o.length].join("/");
      if (r === n - 1) out += s + " ";
      if (i === 2 && r === 1) proto.p = 20;
      if (i === 3 && r === 2) Object.setPrototypeOf(proto, { q: 1, p: 30 });
    }
  }
  return out;
}
const inherits: any = Object.create(proto);
inherits.k = 3;
const many: any = {};
for (let j = 0; j < 12; j++) many["z" + j] = j;
const getter = {
  get k() {
    return "g";
  },
  p: 5,
};
const viaProto = Object.create({
  get k() {
    return "pg";
  },
});
const fn = Object.assign(function f() {}, { k: "fk", z9: "fz" });
const xs: any[] = [{ k: 1, p: 2 }, new Base(), inherits, many, getter, viaProto, "str", 42, [1, 2, 3], fn, { k: 1, p: 2 }];
print(readAll(xs, 4));
print(readAll([{ k: 1, p: 2 }, { p: 2, k: 1 }], 3), readAll([inherits, inherits], 3));
print(check(() => readAll([{ k: 1 }, null], 2)), check(() => readAll([undefined], 1)));
// Writes: own slots, an added property, a struct's field, a setter, frozen and sealed objects
// (a module's code is strict: a write that fails throws), a property deleted.
class P implements Struct {
  x: f64;
  n: i32;
  constructor(x: number, n: number) {
    this.x = x;
    this.n = n;
  }
}
let setterSaw = "";
function writeAll(xs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      const o = xs[i];
      o.x = r + 0.5;
      o.n = r;
      if (r === n - 1) out += [o.x, o.n].join("/") + " ";
    }
  }
  return out;
}
const plain: any = { x: 0, n: 0 };
const withSetter = {
  x: 0,
  set n(v: number) {
    setterSaw += v;
  },
};
const inheritedSetter = Object.create({
  set x(v: number) {
    setterSaw += "x" + v;
  },
});
print(writeAll([plain, new P(0, 0), { n: 1, x: 2 }, withSetter, inheritedSetter, plain], 3), setterSaw);
const deleted: any = { x: 1, n: 2 };
delete deleted.x;
print(writeAll([plain, deleted, new P(1, 1)], 2), Object.keys(deleted).join());
// A struct's fields, then receivers that refuse the write.
const p = new P(0, 0);
print(writeAll([p], 2), check(() => writeAll([p, { x: 1, n: 1 }, Object.freeze({ x: 1, n: 1 })], 2)), p.x, p.n);
print(check(() => writeAll([plain, Object.seal({ x: 1 })], 2)), check(() => writeAll([plain, Object.preventExtensions({})], 1)));
