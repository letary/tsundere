// Vector math the way game code writes it: a Vec3 class whose small methods return new vectors
// (add, sub, scale, dot, length), in a hot loop: agents steer toward their targets, damp their
// velocities and move. Every operation makes a short-lived vector.
class Vec3 {
  constructor(x, y, z) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
  add(o) {
    return new Vec3(this.x + o.x, this.y + o.y, this.z + o.z);
  }
  sub(o) {
    return new Vec3(this.x - o.x, this.y - o.y, this.z - o.z);
  }
  scale(k) {
    return new Vec3(this.x * k, this.y * k, this.z * k);
  }
  dot(o) {
    return this.x * o.x + this.y * o.y + this.z * o.z;
  }
  length() {
    return Math.sqrt(this.dot(this));
  }
}

class Agent {
  constructor(pos, vel, target) {
    this.pos = pos;
    this.vel = vel;
    this.target = target;
  }
}

// Park-Miller: every value exact in a double, so every engine draws the same numbers.
let seed = 42;
function rand() {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
}

function randomVec(r) {
  return new Vec3(rand() * 2 * r - r, rand() * 2 * r - r, rand() * 2 * r - r);
}

function makeAgents(n) {
  const agents = [];
  for (let i = 0; i < n; i++) {
    agents.push(new Agent(randomVec(50), new Vec3(0, 0, 0), randomVec(50)));
  }
  return agents;
}

function step(agents, dt) {
  let s = 0;
  for (let i = 0; i < agents.length; i++) {
    const a = agents[i];
    const to = a.target.sub(a.pos);
    const dist = to.length();
    const dir = to.scale(1 / (dist + 0.001));
    a.vel = a.vel.scale(0.98).add(dir.scale(20 * dt));
    a.pos = a.pos.add(a.vel.scale(dt));
    s += a.vel.dot(dir);
  }
  return s;
}

function main() {
  const agents = makeAgents(1000);
  let total = 0;
  for (let frame = 0; frame < 600; frame++) {
    total += step(agents, 0.016);
  }
  for (let i = 0; i < agents.length; i++) {
    const p = agents[i].pos;
    total += p.x + p.y + p.z;
  }
  return total;
}
