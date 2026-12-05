// bench/mat4.js with declared types: the matrices and points are Float32Arrays declared by their
// class, the numbers f64 / i32; the locals read from a matrix declare nothing and are inferred
// (docs/language.md, "Inference").
function rotationY(out: Float32Array, t: f64, k: f64, tx: f64, ty: f64, tz: f64): void {
  // cos and sin of the angle whose half-tangent is t: rational, so every engine computes the same.
  const c: f64 = (1 - t * t) / (1 + t * t);
  const s: f64 = (2 * t) / (1 + t * t);
  out[0] = c * k;
  out[1] = 0;
  out[2] = -s * k;
  out[3] = 0;
  out[4] = 0;
  out[5] = k;
  out[6] = 0;
  out[7] = 0;
  out[8] = s * k;
  out[9] = 0;
  out[10] = c * k;
  out[11] = 0;
  out[12] = tx;
  out[13] = ty;
  out[14] = tz;
  out[15] = 1;
}

function rotationX(out: Float32Array, t: f64): void {
  const c: f64 = (1 - t * t) / (1 + t * t);
  const s: f64 = (2 * t) / (1 + t * t);
  out[0] = 1;
  out[1] = 0;
  out[2] = 0;
  out[3] = 0;
  out[4] = 0;
  out[5] = c;
  out[6] = s;
  out[7] = 0;
  out[8] = 0;
  out[9] = -s;
  out[10] = c;
  out[11] = 0;
  out[12] = 0;
  out[13] = 0;
  out[14] = 0;
  out[15] = 1;
}

// out = a * b (gl-matrix's mat4.multiply; out may be a or b).
function multiply(out: Float32Array, a: Float32Array, b: Float32Array): void {
  const a00 = a[0], a01 = a[1], a02 = a[2], a03 = a[3];
  const a10 = a[4], a11 = a[5], a12 = a[6], a13 = a[7];
  const a20 = a[8], a21 = a[9], a22 = a[10], a23 = a[11];
  const a30 = a[12], a31 = a[13], a32 = a[14], a33 = a[15];
  let b0 = b[0], b1 = b[1], b2 = b[2], b3 = b[3];
  out[0] = b0 * a00 + b1 * a10 + b2 * a20 + b3 * a30;
  out[1] = b0 * a01 + b1 * a11 + b2 * a21 + b3 * a31;
  out[2] = b0 * a02 + b1 * a12 + b2 * a22 + b3 * a32;
  out[3] = b0 * a03 + b1 * a13 + b2 * a23 + b3 * a33;
  b0 = b[4]; b1 = b[5]; b2 = b[6]; b3 = b[7];
  out[4] = b0 * a00 + b1 * a10 + b2 * a20 + b3 * a30;
  out[5] = b0 * a01 + b1 * a11 + b2 * a21 + b3 * a31;
  out[6] = b0 * a02 + b1 * a12 + b2 * a22 + b3 * a32;
  out[7] = b0 * a03 + b1 * a13 + b2 * a23 + b3 * a33;
  b0 = b[8]; b1 = b[9]; b2 = b[10]; b3 = b[11];
  out[8] = b0 * a00 + b1 * a10 + b2 * a20 + b3 * a30;
  out[9] = b0 * a01 + b1 * a11 + b2 * a21 + b3 * a31;
  out[10] = b0 * a02 + b1 * a12 + b2 * a22 + b3 * a32;
  out[11] = b0 * a03 + b1 * a13 + b2 * a23 + b3 * a33;
  b0 = b[12]; b1 = b[13]; b2 = b[14]; b3 = b[15];
  out[12] = b0 * a00 + b1 * a10 + b2 * a20 + b3 * a30;
  out[13] = b0 * a01 + b1 * a11 + b2 * a21 + b3 * a31;
  out[14] = b0 * a02 + b1 * a12 + b2 * a22 + b3 * a32;
  out[15] = b0 * a03 + b1 * a13 + b2 * a23 + b3 * a33;
}

// Transforms n points (x, y, z, packed) by m into out (gl-matrix's vec3.transformMat4); the sum
// of the coordinates.
function transformPoints(out: Float32Array, m: Float32Array, pts: Float32Array, n: i32): f64 {
  const m0 = m[0], m1 = m[1], m2 = m[2], m3 = m[3];
  const m4 = m[4], m5 = m[5], m6 = m[6], m7 = m[7];
  const m8 = m[8], m9 = m[9], m10 = m[10], m11 = m[11];
  const m12 = m[12], m13 = m[13], m14 = m[14], m15 = m[15];
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const j: i32 = i32(i * 3);
    const x = pts[j], y = pts[j + 1], z = pts[j + 2];
    const w = m3 * x + m7 * y + m11 * z + m15;
    const rx = (m0 * x + m4 * y + m8 * z + m12) / w;
    const ry = (m1 * x + m5 * y + m9 * z + m13) / w;
    const rz = (m2 * x + m6 * y + m10 * z + m14) / w;
    out[j] = rx;
    out[j + 1] = ry;
    out[j + 2] = rz;
    s += rx + ry + rz;
  }
  return s;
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
  const locals: Float32Array[] = [];
  const world: Float32Array[] = [];
  const tilt = new Float32Array(16);
  for (let i: i32 = 0; i < nodes; i++) {
    const m = new Float32Array(16);
    rotationY(m, rand() - 0.5, 0.9 + rand() * 0.2, rand() * 2 - 1, rand() * 2 - 1, rand() * 2 - 1);
    rotationX(tilt, rand() - 0.5);
    multiply(m, m, tilt);
    locals.push(m);
    world.push(new Float32Array(16));
  }
  const pts = new Float32Array(points * 3);
  for (let i: i32 = 0; i < pts.length; i++) pts[i] = rand() * 2 - 1;
  const out = new Float32Array(points * 3);
  let sum: f64 = 0;
  for (let frame: i32 = 0; frame < 400; frame++) {
    rotationY(world[0], frame * 0.005, 1, 0, 0, 0);
    for (let i: i32 = 1; i < nodes; i++) {
      multiply(world[i], world[(i - 1) >> 1], locals[i]);
    }
    for (let i: i32 = 0; i < nodes; i++) {
      sum += transformPoints(out, world[i], pts, points);
    }
  }
  return sum;
}
