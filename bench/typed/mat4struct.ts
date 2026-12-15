// bench/mat4struct.js with declared types: Mat4 and Vec3 are classes of f64 fields, the
// methods and functions declare their parameters and results. `mul` and `transform` still return
// new instances, as the untyped program does.
// `implements Struct` says nothing to the engine: through chisel (bench/bundled.ts) it makes a field
// declared `Vec3` a value its object holds, as the LeCodes SDK's own Vec3 says it.
class Vec3 implements Struct {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}

class Mat4 {
  // Column-major: m0..m3 the first column.
  m0: f64 = 0;
  m1: f64 = 0;
  m2: f64 = 0;
  m3: f64 = 0;
  m4: f64 = 0;
  m5: f64 = 0;
  m6: f64 = 0;
  m7: f64 = 0;
  m8: f64 = 0;
  m9: f64 = 0;
  m10: f64 = 0;
  m11: f64 = 0;
  m12: f64 = 0;
  m13: f64 = 0;
  m14: f64 = 0;
  m15: f64 = 0;
  constructor(
    m0: number, m1: number, m2: number, m3: number, m4: number, m5: number, m6: number, m7: number,
    m8: number, m9: number, m10: number, m11: number, m12: number, m13: number, m14: number, m15: number,
  ) {
    this.m0 = m0;
    this.m1 = m1;
    this.m2 = m2;
    this.m3 = m3;
    this.m4 = m4;
    this.m5 = m5;
    this.m6 = m6;
    this.m7 = m7;
    this.m8 = m8;
    this.m9 = m9;
    this.m10 = m10;
    this.m11 = m11;
    this.m12 = m12;
    this.m13 = m13;
    this.m14 = m14;
    this.m15 = m15;
  }
  // this * b
  mul(b: Mat4): Mat4 {
    const a: Mat4 = this;
    return new Mat4(
      b.m0 * a.m0 + b.m1 * a.m4 + b.m2 * a.m8 + b.m3 * a.m12,
      b.m0 * a.m1 + b.m1 * a.m5 + b.m2 * a.m9 + b.m3 * a.m13,
      b.m0 * a.m2 + b.m1 * a.m6 + b.m2 * a.m10 + b.m3 * a.m14,
      b.m0 * a.m3 + b.m1 * a.m7 + b.m2 * a.m11 + b.m3 * a.m15,
      b.m4 * a.m0 + b.m5 * a.m4 + b.m6 * a.m8 + b.m7 * a.m12,
      b.m4 * a.m1 + b.m5 * a.m5 + b.m6 * a.m9 + b.m7 * a.m13,
      b.m4 * a.m2 + b.m5 * a.m6 + b.m6 * a.m10 + b.m7 * a.m14,
      b.m4 * a.m3 + b.m5 * a.m7 + b.m6 * a.m11 + b.m7 * a.m15,
      b.m8 * a.m0 + b.m9 * a.m4 + b.m10 * a.m8 + b.m11 * a.m12,
      b.m8 * a.m1 + b.m9 * a.m5 + b.m10 * a.m9 + b.m11 * a.m13,
      b.m8 * a.m2 + b.m9 * a.m6 + b.m10 * a.m10 + b.m11 * a.m14,
      b.m8 * a.m3 + b.m9 * a.m7 + b.m10 * a.m11 + b.m11 * a.m15,
      b.m12 * a.m0 + b.m13 * a.m4 + b.m14 * a.m8 + b.m15 * a.m12,
      b.m12 * a.m1 + b.m13 * a.m5 + b.m14 * a.m9 + b.m15 * a.m13,
      b.m12 * a.m2 + b.m13 * a.m6 + b.m14 * a.m10 + b.m15 * a.m14,
      b.m12 * a.m3 + b.m13 * a.m7 + b.m14 * a.m11 + b.m15 * a.m15,
    );
  }
  // The point p transformed, divided by w.
  transform(p: Vec3): Vec3 {
    const w: f64 = this.m3 * p.x + this.m7 * p.y + this.m11 * p.z + this.m15;
    return new Vec3(
      (this.m0 * p.x + this.m4 * p.y + this.m8 * p.z + this.m12) / w,
      (this.m1 * p.x + this.m5 * p.y + this.m9 * p.z + this.m13) / w,
      (this.m2 * p.x + this.m6 * p.y + this.m10 * p.z + this.m14) / w,
    );
  }
}

// cos and sin of the angle whose half-tangent is t: rational, so every engine computes the same.
function rotationY(t: f64, k: f64, tx: f64, ty: f64, tz: f64): Mat4 {
  const c: f64 = (1 - t * t) / (1 + t * t);
  const s: f64 = (2 * t) / (1 + t * t);
  return new Mat4(c * k, 0, -s * k, 0, 0, k, 0, 0, s * k, 0, c * k, 0, tx, ty, tz, 1);
}

function rotationX(t: f64): Mat4 {
  const c: f64 = (1 - t * t) / (1 + t * t);
  const s: f64 = (2 * t) / (1 + t * t);
  return new Mat4(1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1);
}

// Park-Miller: every value exact in a double, so every engine draws the same numbers.
let seed: f64 = 3;
function rand(): f64 {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
}

function main() {
  const nodes: i32 = 255;
  const points: i32 = 16;
  const locals: Mat4[] = [];
  const world: Mat4[] = [];
  for (let i: i32 = 0; i < nodes; i++) {
    const m: Mat4 = rotationY(rand() - 0.5, 0.9 + rand() * 0.2, rand() * 2 - 1, rand() * 2 - 1, rand() * 2 - 1);
    locals.push(m.mul(rotationX(rand() - 0.5)));
    world.push(m);
  }
  const pts: Vec3[] = [];
  for (let i: i32 = 0; i < points; i++) {
    const x: f64 = rand() * 2 - 1;
    const y: f64 = rand() * 2 - 1;
    pts.push(new Vec3(x, y, rand() * 2 - 1));
  }
  let sum: f64 = 0;
  for (let frame: i32 = 0; frame < 400; frame++) {
    world[0] = rotationY(frame * 0.005, 1, 0, 0, 0);
    for (let i: i32 = 1; i < nodes; i++) {
      world[i] = world[(i - 1) >> 1].mul(locals[i]);
    }
    for (let i: i32 = 0; i < nodes; i++) {
      const m: Mat4 = world[i];
      for (let j: i32 = 0; j < points; j++) {
        const r: Vec3 = m.transform(pts[j]);
        sum += r.x + r.y + r.z;
      }
    }
  }
  return sum;
}
