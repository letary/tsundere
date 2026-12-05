// Particles: an array of objects, each holding a position and a velocity Vec3 and a mass,
// integrated for a number of frames under gravity, drag and a pull toward a moving attractor,
// bouncing off the floor. The vectors are updated in place: nothing is allocated per frame.
class Vec3 {
  constructor(x, y, z) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}

class Particle {
  constructor(pos, vel, mass) {
    this.pos = pos;
    this.vel = vel;
    this.mass = mass;
  }
}

// Park-Miller: every value exact in a double, so every engine draws the same numbers.
let seed = 7;
function rand() {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
}

function makeParticles(n) {
  const ps = [];
  for (let i = 0; i < n; i++) {
    const pos = new Vec3(rand() * 20 - 10, rand() * 10, rand() * 20 - 10);
    const vel = new Vec3(rand() * 2 - 1, rand() * 2 - 1, rand() * 2 - 1);
    ps.push(new Particle(pos, vel, 0.5 + rand()));
  }
  return ps;
}

function simulate(ps, frames, dt) {
  const gy = -9.81;
  const drag = 0.1;
  const pull = 40;
  for (let f = 0; f < frames; f++) {
    // The attractor sweeps back and forth along x.
    const ax = 10 * ((f % 100) / 50 - 1);
    const ay = 5;
    const az = 0;
    for (let i = 0; i < ps.length; i++) {
      const p = ps[i];
      const pos = p.pos;
      const vel = p.vel;
      const dx = ax - pos.x;
      const dy = ay - pos.y;
      const dz = az - pos.z;
      const d2 = dx * dx + dy * dy + dz * dz + 1;
      const k = pull / (d2 * Math.sqrt(d2));
      const im = 1 / p.mass;
      const fx = dx * k - drag * vel.x;
      const fy = dy * k - drag * vel.y;
      const fz = dz * k - drag * vel.z;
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
  const ps = makeParticles(4000);
  simulate(ps, 500, 0.01);
  let sum = 0;
  for (let i = 0; i < ps.length; i++) {
    const pos = ps[i].pos;
    sum += pos.x + pos.y + pos.z;
  }
  return sum;
}
