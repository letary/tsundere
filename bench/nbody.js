// N-body on plain objects. The force loop goes through short-lived vector objects on purpose:
// allocating and releasing them is part of what this measures.
function vec(x, y, z) {
  return { x: x, y: y, z: z };
}

function sub(a, b) {
  return { x: a.x - b.x, y: a.y - b.y, z: a.z - b.z };
}

function scale(a, k) {
  return { x: a.x * k, y: a.y * k, z: a.z * k };
}

function body(x, y, z, vx, vy, vz, mass) {
  return { pos: vec(x, y, z), vel: vec(vx, vy, vz), mass: mass };
}

function makeBodies() {
  const PI = 3.141592653589793;
  const SOLAR_MASS = 4 * PI * PI;
  const DAYS = 365.24;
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

function advance(bodies, dt) {
  const n = bodies.length;
  for (let i = 0; i < n; i++) {
    const bi = bodies[i];
    for (let j = i + 1; j < n; j++) {
      const bj = bodies[j];
      const d = sub(bi.pos, bj.pos);
      const dist2 = d.x * d.x + d.y * d.y + d.z * d.z;
      const mag = dt / (dist2 * Math.sqrt(dist2));
      const di = scale(d, bj.mass * mag);
      const dj = scale(d, bi.mass * mag);
      bi.vel = sub(bi.vel, di);
      bj.vel = { x: bj.vel.x + dj.x, y: bj.vel.y + dj.y, z: bj.vel.z + dj.z };
    }
  }
  for (let i = 0; i < n; i++) {
    const b = bodies[i];
    const step = scale(b.vel, dt);
    b.pos.x += step.x;
    b.pos.y += step.y;
    b.pos.z += step.z;
  }
}

function energy(bodies) {
  let e = 0;
  const n = bodies.length;
  for (let i = 0; i < n; i++) {
    const bi = bodies[i];
    const v = bi.vel;
    e += 0.5 * bi.mass * (v.x * v.x + v.y * v.y + v.z * v.z);
    for (let j = i + 1; j < n; j++) {
      const d = sub(bi.pos, bodies[j].pos);
      e -= (bi.mass * bodies[j].mass) / Math.sqrt(d.x * d.x + d.y * d.y + d.z * d.z);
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
