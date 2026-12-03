// The program of struct-fields.ts as the text a bundler prints of it: no types, so the classes are
// ordinary (the text path, a device's fallback compiler, sees no marker). The same results.
const cx = (v) => v.x ?? v[0];
const cy = (v) => v.y ?? v[1];
const cz = (v) => v.z ?? v[2];

class Vec3 {
  x;
  y;
  z;
  constructor(x = 0, y = 0, z = 0) {
    if (typeof x === "number") {
      this.x = x;
      this.y = y;
      this.z = z;
    } else {
      this.x = cx(x);
      this.y = cy(x);
      this.z = cz(x);
    }
  }
  set(x, y, z) {
    this.x = x;
    this.y = y;
    this.z = z;
    return this;
  }
  add(v) {
    return new Vec3(this.x + cx(v), this.y + cy(v), this.z + cz(v));
  }
  sub(v) {
    return new Vec3(this.x - cx(v), this.y - cy(v), this.z - cz(v));
  }
  scale(s) {
    return new Vec3(this.x * s, this.y * s, this.z * s);
  }
  negate() {
    return new Vec3(-this.x, -this.y, -this.z);
  }
  dot(v) {
    return this.x * cx(v) + this.y * cy(v) + this.z * cz(v);
  }
  cross(v) {
    const bx = cx(v), by = cy(v), bz = cz(v);
    return new Vec3(this.y * bz - this.z * by, this.z * bx - this.x * bz, this.x * by - this.y * bx);
  }
  lengthSq() {
    return this.x * this.x + this.y * this.y + this.z * this.z;
  }
  addIn(v) {
    this.x += v.x;
    this.y += v.y;
    this.z += v.z;
    return this;
  }
  mulIn(k) {
    this.x *= k;
    this.y *= k;
    this.z *= k;
    return this;
  }
  toArray() {
    return [this.x, this.y, this.z];
  }
}

class Quat {
  x = 0;
  y = 0;
  z = 0;
  w = 1;
  constructor(x = 0, y = 0, z = 0, w = 1) {
    this.x = x;
    this.y = y;
    this.z = z;
    this.w = w;
  }
}

class Plain {
  x = 7;
  y = 8;
  z = 9;
}

class Cell {
  i;
  j;
  constructor(i, j) {
    this.i = i;
    this.j = j;
  }
  sum(o) {
    return this.i + o.i | this.j ^ o.j;
  }
}
const a = new Vec3(1, 2, 3);
const b = new Vec3([4, 5, 6]);
const show = (v) => print(v.x, v.y, v.z);
show(a);
show(b);
show(a.add(b));
show(a.sub(b).scale(0.5));
show(a.cross(b).negate());
print(a.dot(b), a.lengthSq(), b.lengthSq());
show(a.add([10, 20, 30]));
show(a.add(new Float32Array([0.5, 1.5, 2.5])));
show(a.add({ x: 1, y: 1, z: 1 }));
show(a.add(new Plain));
show(a.add(new Quat(1, 2, 3, 4)));
print(a.dot([1, 0, 0]), a.dot(new Quat(1, 1, 1)), a.dot(new Plain));
show(new Vec3(new Quat(5, 6, 7)));
show(new Vec3({ x: "1", y: 2, z: 3 }));
show(Vec3.prototype.add.call({ x: 1, y: 2, z: 3 }, b));
print(Vec3.prototype.dot.call([1, 2, 3], b));
const p = new Vec3(0, 0, 0);
for (let i = 0;i < 5; i++)
  p.addIn(b).mulIn(0.5);
show(p);
const q = { x: 1, y: 2, z: 3 };
q.x += 10;
q.y *= 2;
print(q.x, q.y, q.z);
const c1 = new Cell(5, 6);
const c2 = new Cell(2 ** 31 - 1, 3);
print(c1.sum(c2), c2.i + 1, c1.sum({ i: 1, j: 2 }));
print(JSON.stringify(a), Object.keys(b).join(), { ...a }.z, a.toArray().join(), a instanceof Vec3);
for (const k in b)
  print(k, b[k]);
