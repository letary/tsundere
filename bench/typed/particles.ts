// bench/particles.js with declared types: Vec3 and Particle are classes with typed fields (f64
// fields, two vector fields: docs/language.md, "Typed fields"), the locals are f64.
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

class Particle {
  pos: Vec3;
  vel: Vec3;
  mass: f64 = 0;
  constructor(pos: Vec3, vel: Vec3, mass: number) {
    this.pos = pos;
    this.vel = vel;
    this.mass = mass;
  }
}

// Park-Miller: every value exact in a double, so every engine draws the same numbers.
let seed: f64 = 7;
function rand(): f64 {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
}

function makeParticles(n: i32): Particle[] {
  const ps: Particle[] = [];
  for (let i: i32 = 0; i < n; i++) {
    const pos = new Vec3(rand() * 20 - 10, rand() * 10, rand() * 20 - 10);
    const vel = new Vec3(rand() * 2 - 1, rand() * 2 - 1, rand() * 2 - 1);
    ps.push(new Particle(pos, vel, 0.5 + rand()));
  }
  return ps;
}

function simulate(ps: Particle[], frames: i32, dt: f64): void {
  const gy: f64 = -9.81;
  const drag: f64 = 0.1;
  const pull: f64 = 40;
  const n: i32 = ps.length;
  for (let f: i32 = 0; f < frames; f++) {
    // The attractor sweeps back and forth along x.
    const ax: f64 = 10 * ((f % 100) / 50 - 1);
    const ay: f64 = 5;
    const az: f64 = 0;
    for (let i: i32 = 0; i < n; i++) {
      const p: Particle = ps[i];
      const pos: Vec3 = p.pos;
      const vel: Vec3 = p.vel;
      const dx: f64 = ax - pos.x;
      const dy: f64 = ay - pos.y;
      const dz: f64 = az - pos.z;
      const d2: f64 = dx * dx + dy * dy + dz * dz + 1;
      const k: f64 = pull / (d2 * Math.sqrt(d2));
      const im: f64 = 1 / p.mass;
      const fx: f64 = dx * k - drag * vel.x;
      const fy: f64 = dy * k - drag * vel.y;
      const fz: f64 = dz * k - drag * vel.z;
      vel.x += fx * im * dt;
      vel.y += (fy * im + gy) * dt;
      vel.z += fz * im * dt;
      pos.x += vel.x * dt;
      pos.y += vel.y * dt;
      pos.z += vel.z * dt;
      if (pos.y < 0) {
        pos.y = -pos.y;
        vel.y = -vel.y * 0.8;
      }
    }
  }
}

function main() {
  const ps: Particle[] = makeParticles(4000);
  simulate(ps, 500, 0.01);
  let sum: f64 = 0;
  const n: i32 = ps.length;
  for (let i: i32 = 0; i < n; i++) {
    const pos: Vec3 = ps[i].pos;
    sum += pos.x + pos.y + pos.z;
  }
  return sum;
}
