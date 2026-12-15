// bench/nbody.js with declared types: the vectors are classes of f64 fields and the bodies a
// class with two vector fields (docs/language.md, "Typed fields"). The force
// loop still makes a vector per operation, as the untyped program does.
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

class Body {
  pos: Vec3;
  vel: Vec3;
  mass: f64 = 0;
  constructor(pos: Vec3, vel: Vec3, mass: number) {
    this.pos = pos;
    this.vel = vel;
    this.mass = mass;
  }
}

function sub(a: Vec3, b: Vec3): Vec3 {
  return new Vec3(a.x - b.x, a.y - b.y, a.z - b.z);
}

function scale(a: Vec3, k: f64): Vec3 {
  return new Vec3(a.x * k, a.y * k, a.z * k);
}

function body(x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64): Body {
  return new Body(new Vec3(x, y, z), new Vec3(vx, vy, vz), mass);
}

function makeBodies(): Body[] {
  const PI: f64 = 3.141592653589793;
  const SOLAR_MASS: f64 = 4 * PI * PI;
  const DAYS: f64 = 365.24;
  return [
    body(0, 0, 0, 0, 0, 0, SOLAR_MASS),
    body(
      4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
      1.66007664274403694e-03 * DAYS, 7.69901118419740425e-03 * DAYS, -6.90460016972063023e-05 * DAYS,
      9.54791938424326609e-04 * SOLAR_MASS),
    body(
      8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
      -2.76742510726862411e-03 * DAYS, 4.99852801234917238e-03 * DAYS, 2.30417297573763929e-05 * DAYS,
      2.85885980666130812e-04 * SOLAR_MASS),
    body(
      1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
      2.96460137564761618e-03 * DAYS, 2.37847173959480950e-03 * DAYS, -2.96589568540237556e-05 * DAYS,
      4.36624404335156298e-05 * SOLAR_MASS),
    body(
      1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
      2.68067772490389322e-03 * DAYS, 1.62824170038242295e-03 * DAYS, -9.51592254519715870e-05 * DAYS,
      5.15138902046611451e-05 * SOLAR_MASS),
  ];
}

function advance(bodies: Body[], dt: f64) {
  const n: i32 = bodies.length;
  for (let i: i32 = 0; i < n; i++) {
    const bi: Body = bodies[i];
    for (let j: i32 = i32(i + 1); j < n; j++) {
      const bj: Body = bodies[j];
      const d: Vec3 = sub(bi.pos, bj.pos);
      const dist2: f64 = d.x * d.x + d.y * d.y + d.z * d.z;
      const mag: f64 = dt / (dist2 * Math.sqrt(dist2));
      const di: Vec3 = scale(d, bj.mass * mag);
      const dj: Vec3 = scale(d, bi.mass * mag);
      bi.vel = sub(bi.vel, di);
      bj.vel = new Vec3(bj.vel.x + dj.x, bj.vel.y + dj.y, bj.vel.z + dj.z);
    }
  }
  for (let i: i32 = 0; i < n; i++) {
    const b: Body = bodies[i];
    const step: Vec3 = scale(b.vel, dt);
    b.pos.x += step.x;
    b.pos.y += step.y;
    b.pos.z += step.z;
  }
}

function energy(bodies: Body[]): f64 {
  let e: f64 = 0;
  const n: i32 = bodies.length;
  for (let i: i32 = 0; i < n; i++) {
    const bi: Body = bodies[i];
    const v: Vec3 = bi.vel;
    e += f64(0.5 * bi.mass * (v.x * v.x + v.y * v.y + v.z * v.z));
    for (let j: i32 = i32(i + 1); j < n; j++) {
      const d: Vec3 = sub(bi.pos, bodies[j].pos);
      e -= f64((bi.mass * bodies[j].mass) / Math.sqrt(d.x * d.x + d.y * d.y + d.z * d.z));
    }
  }
  return e;
}

function main() {
  const bodies = makeBodies();
  for (let i = 0; i < 100000; i++) {
    advance(bodies, 0.01);
  }
  return energy(bodies);
}
