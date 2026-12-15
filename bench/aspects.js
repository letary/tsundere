// bench/typed/aspects.ts without its types (what it measures is said there): a game's frame as the
// LeCodes SDK runs it, each class's instances ticked by a loop of its own.

class Host {
  x = 0;
  y = 0;
  z = 0;
  yaw = 0;
  writes = 0;
  _writeVec(key, x, y, z) {
    if (key === "position") {
      this.x = x;
      this.y = y;
      this.z = z;
    } else {
      this.yaw = y;
    }
    this.writes++;
  }
}

class Aspect {
  node = null;
  generated = undefined;
  scene = undefined;
  _phases = 0;
  _live = false;
  _listeners = null;
  static updateOrder = 0;
  static updateWhilePaused = false;
}

class Mover extends Aspect {
  x = 0;
  z = 0;
  vx = 1;
  vz = 2;
  update(dt) {
    this.vx = this.vx * 0.999 + this.z * 0.001;
    this.vz = this.vz * 0.999 - this.x * 0.001;
    this.x += this.vx * dt;
    this.z += this.vz * dt;
  }
  static _tickUpdate = [
    this.prototype.update,
    function(items, n, dt) {
      const count = n | 0;
      tick:
        for (let i = 0;i < count; i++) {
          const a = items[i];
          if (a === null)
            continue;
          a.vx = a.vx * 0.999 + a.z * 0.001;
          a.vz = a.vz * 0.999 - a.x * 0.001;
          a.x += a.vx * dt;
          a.z += a.vz * dt;
        }
    }
  ];
}

class Wide extends Mover {
  heat = 0;
  label = "wide";
  static updateOrder = 5;
}

class Caller extends Aspect {
  x = 0;
  z = 0;
  vx = 1;
  vz = 2;
  step(dt) {
    this.vx = this.vx * 0.999 + this.z * 0.001;
    this.vz = this.vz * 0.999 - this.x * 0.001;
    this.x += this.vx * dt;
    this.z += this.vz * dt;
  }
  update(dt) {
    this.step(dt);
  }
  static _tickUpdate = [
    this.prototype.update,
    function(items, n, dt) {
      const count = n | 0;
      tick:
        for (let i = 0;i < count; i++) {
          const a = items[i];
          if (a === null)
            continue;
          a.step(dt);
        }
    }
  ];
}

class Controls {
  tx = 8;
  tz = 5;
  sprint = false;
}

class Walker extends Aspect {
  controls = null;
  x = 0;
  y = 0;
  z = 0;
  yaw = 0;
  speed = 2;
  tx = 0;
  tz = 0;
  sprint = false;
  phase = 0;
  steer(dt) {
    const dx = this.tx - this.x;
    const dz = this.tz - this.z;
    const d = Math.sqrt(dx * dx + dz * dz) + 0.000001;
    const v = this.sprint ? this.speed * 2 : this.speed;
    this.x += dx / d * v * dt;
    this.z += dz / d * v * dt;
    this.yaw += (Math.atan2(dx, dz) - this.yaw) * 0.1;
  }
  gait(dt) {
    this.phase += dt * this.speed;
    if (this.phase > 1)
      this.phase -= 1;
    this.y = Math.abs(this.phase - 0.5) * 0.2;
  }
  update(dt) {
    const c = this.controls;
    this.tx = c.tx;
    this.tz = c.tz;
    this.sprint = c.sprint;
    const step = Math.min(dt, 1 / 20);
    this.steer(step);
    this.gait(step);
    this.node._writeVec("position", this.x, this.y, this.z);
    this.node._writeVec("eulerAngles", 0, this.yaw, 0);
  }
  static updateOrder = 10;
  static _tickUpdate = [
    this.prototype.update,
    function(items, n, dt) {
      const count = n | 0;
      tick:
        for (let i = 0;i < count; i++) {
          const a = items[i];
          if (a === null)
            continue;
          const c = a.controls;
          a.tx = c.tx;
          a.tz = c.tz;
          a.sprint = c.sprint;
          const step = Math.min(dt, 1 / 20);
          a.steer(step);
          a.gait(step);
          a.node._writeVec("position", a.x, a.y, a.z);
          a.node._writeVec("eulerAngles", 0, a.yaw, 0);
        }
    }
  ];
}

class Batch {
  items = [];
  count = 0;
  holes = false;
  ctor;
  order;
  run;
  constructor(ctor, run) {
    this.ctor = ctor;
    this.order = ctor.updateOrder;
    this.run = run;
  }
}
const generic = (items, n, dt) => {
  for (let i = 0;i < n; i++) {
    const a = items[i];
    if (a === null)
      continue;
    a.update(dt);
  }
};

class Phase {
  batches = [];
  byClass = new Map;
  running = false;
  holes = false;
  paused = false;
  add(a) {
    const ctor = a.constructor;
    let batch = this.byClass.get(ctor);
    if (batch === undefined) {
      const made = ctor._tickUpdate;
      batch = new Batch(ctor, made !== undefined && made[0] === a.update ? made[1] : generic);
      this.byClass.set(ctor, batch);
      this.batches.push(batch);
      this.batches.sort((p, q) => p.order - q.order);
    }
    batch.items.push(a);
    a._phases |= 2;
    a._live = true;
  }
  remove(a) {
    const batch = this.byClass.get(a.constructor);
    const i = batch.items.indexOf(a);
    if (this.running) {
      batch.items[i] = null;
      batch.holes = this.holes = true;
    } else {
      batch.items.splice(i, 1);
    }
    a._phases = 0;
    a._live = false;
  }
  run(dt) {
    const batches = this.batches;
    const n = batches.length;
    for (let i = 0;i < n; i++)
      batches[i].count = batches[i].items.length;
    this.running = true;
    for (let i = 0;i < n; i++) {
      const batch = batches[i];
      if (batch.count === 0 || this.paused && batch.ctor.updateWhilePaused !== true)
        continue;
      batch.run(batch.items, batch.count, dt);
    }
    this.running = false;
    if (this.holes)
      this.compact();
  }
  compact() {
    this.holes = false;
    for (const batch of this.batches) {
      if (!batch.holes)
        continue;
      batch.holes = false;
      const items = batch.items;
      let w = 0;
      for (let r = 0;r < items.length; r++) {
        const a = items[r];
        if (a !== null)
          items[w++] = a;
      }
      items.length = w;
    }
  }
}

class Blinker extends Aspect {
  phaseOf = null;
  victim = null;
  frame = 0;
  update(_dt) {
    this.frame++;
    if (this.frame % 50 === 0)
      this.phaseOf.remove(this.victim);
    else if (this.frame % 50 === 1 && this.frame > 1)
      this.phaseOf.add(this.victim);
  }
  static updateOrder = -1;
}
const MOVERS = 2000;
const WIDES = 500;
const CALLERS = 2000;
const WALKERS = 1000;
const FRAMES = 1000;
function main() {
  const phase = new Phase;
  const controls = new Controls;
  const movers = [];
  for (let i = 0;i < MOVERS; i++) {
    const a = new Mover;
    a.x = i;
    movers.push(a);
    phase.add(a);
  }
  const wides = [];
  for (let i = 0;i < WIDES; i++) {
    const a = new Wide;
    a.x = i * 2;
    wides.push(a);
    phase.add(a);
  }
  const callers = [];
  for (let i = 0;i < CALLERS; i++) {
    const a = new Caller;
    a.x = i;
    callers.push(a);
    phase.add(a);
  }
  const walkers = [];
  for (let i = 0;i < WALKERS; i++) {
    const a = new Walker;
    a.node = new Host;
    a.controls = controls;
    a.x = i % 40 - 20;
    a.z = (i / 40 | 0) - 12;
    a.speed = 1.5 + i % 7 * 0.1;
    walkers.push(a);
    phase.add(a);
  }
  const blinker = new Blinker;
  blinker.phaseOf = phase;
  blinker.victim = movers[7];
  phase.add(blinker);
  for (let f = 0;f < FRAMES; f++) {
    if (f % 120 === 0) {
      controls.tx = -controls.tx;
      controls.sprint = !controls.sprint;
    }
    phase.paused = f % 200 === 199;
    phase.run(1 / 60);
  }
  let sum = 0;
  for (const a of movers)
    sum += a.x + a.z;
  for (const a of wides)
    sum += a.x + a.z + a.heat;
  for (const a of callers)
    sum += a.x + a.z;
  for (const a of walkers)
    sum += a.x + a.z + a.yaw + a.node.x + a.node.yaw + a.node.writes;
  return Math.round(sum * 1000) / 1000;
}
