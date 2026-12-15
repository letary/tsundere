// bench/vecmath.js with declared types: Vec3 is a class of f64 fields, Agent one of three Vec3
// fields (docs/language.md, "Typed fields"), the methods declare their parameters and results. Every
// operation still makes a new vector, as the untyped program does.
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
  add(o: Vec3): Vec3 {
    return new Vec3(this.x + o.x, this.y + o.y, this.z + o.z);
  }
  sub(o: Vec3): Vec3 {
    return new Vec3(this.x - o.x, this.y - o.y, this.z - o.z);
  }
  scale(k: f64): Vec3 {
    return new Vec3(this.x * k, this.y * k, this.z * k);
  }
  dot(o: Vec3): f64 {
    return this.x * o.x + this.y * o.y + this.z * o.z;
  }
  length(): f64 {
    return Math.sqrt(this.dot(this));
  }
}

class Agent {
  pos: Vec3;
  vel: Vec3;
  target: Vec3;
  constructor(pos: Vec3, vel: Vec3, target: Vec3) {
    this.pos = pos;
    this.vel = vel;
    this.target = target;
  }
}

// Park-Miller: every value exact in a double, so every engine draws the same numbers.
let seed: f64 = 42;
function rand(): f64 {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
}

function randomVec(r: f64): Vec3 {
  return new Vec3(rand() * 2 * r - r, rand() * 2 * r - r, rand() * 2 * r - r);
}

function makeAgents(n: i32): Agent[] {
  const agents: Agent[] = [];
  for (let i: i32 = 0; i < n; i++) {
    agents.push(new Agent(randomVec(50), new Vec3(0, 0, 0), randomVec(50)));
  }
  return agents;
}

function step(agents: Agent[], dt: f64): f64 {
  let s: f64 = 0;
  const n: i32 = agents.length;
  for (let i: i32 = 0; i < n; i++) {
    const a: Agent = agents[i];
    const to: Vec3 = a.target.sub(a.pos);
    const dist: f64 = to.length();
    const dir: Vec3 = to.scale(1 / (dist + 0.001));
    a.vel = a.vel.scale(0.98).add(dir.scale(20 * dt));
    a.pos = a.pos.add(a.vel.scale(dt));
    s += a.vel.dot(dir);
  }
  return s;
}

function main() {
  const agents: Agent[] = makeAgents(1000);
  let total: f64 = 0;
  for (let frame: i32 = 0; frame < 600; frame++) {
    total += step(agents, 0.016);
  }
  const n: i32 = agents.length;
  for (let i: i32 = 0; i < n; i++) {
    const p: Vec3 = agents[i].pos;
    total += p.x + p.y + p.z;
  }
  return total;
}
