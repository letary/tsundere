// Rays against spheres: a camera's rays over a grid, each tested against every sphere for the
// nearest hit, the hit shaded by a light and a term from the surface's tangent. Vec3 methods
// return new vectors, so each ray makes many short-lived ones: dot, cross, normalize, the
// nearest-hit search.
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
  cross(o) {
    return new Vec3(this.y * o.z - this.z * o.y, this.z * o.x - this.x * o.z, this.x * o.y - this.y * o.x);
  }
  normalize() {
    const l = Math.sqrt(this.dot(this));
    return l > 0 ? this.scale(1 / l) : new Vec3(0, 0, 0);
  }
}

class Sphere {
  constructor(center, radius) {
    this.center = center;
    this.radius = radius;
  }
}

// Park-Miller: every value exact in a double, so every engine draws the same numbers.
let seed = 11;
function rand() {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
}

function makeSpheres(n) {
  const spheres = [];
  for (let i = 0; i < n; i++) {
    const c = new Vec3(rand() * 8 - 4, rand() * 6 - 3, rand() * 6 + 2);
    spheres.push(new Sphere(c, 0.3 + rand() * 0.7));
  }
  return spheres;
}

// The distance along the ray to the sphere's nearer surface in front, or -1.
function intersect(origin, dir, s) {
  const oc = origin.sub(s.center);
  const b = oc.dot(dir);
  const c = oc.dot(oc) - s.radius * s.radius;
  const disc = b * b - c;
  if (disc < 0) return -1;
  const sq = Math.sqrt(disc);
  const t0 = -b - sq;
  if (t0 > 0.0001) return t0;
  const t1 = -b + sq;
  return t1 > 0.0001 ? t1 : -1;
}

function render(w, h, spheres) {
  const eye = new Vec3(0, 0, -5);
  const forward = new Vec3(0, 0, 1);
  const worldUp = new Vec3(0, 1, 0);
  const right = forward.cross(worldUp).normalize();
  const up = right.cross(forward);
  const light = new Vec3(-1, 2, -1.5).normalize();
  const aspect = h / w;
  let sum = 0;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const u = (2 * x + 1) / w - 1;
      const v = (1 - (2 * y + 1) / h) * aspect;
      const dir = forward.add(right.scale(u)).add(up.scale(v)).normalize();
      let best = 1e30;
      let hit = -1;
      for (let i = 0; i < spheres.length; i++) {
        const t = intersect(eye, dir, spheres[i]);
        if (t > 0 && t < best) {
          best = t;
          hit = i;
        }
      }
      if (hit >= 0) {
        const p = eye.add(dir.scale(best));
        const n = p.sub(spheres[hit].center).normalize();
        const tangent = n.cross(worldUp).normalize();
        const diffuse = Math.max(0, n.dot(light));
        const a = tangent.dot(dir);
        sum += diffuse + 0.25 * a * a + hit * 0.001;
      } else {
        sum += 0.1 * v;
      }
    }
  }
  return sum;
}

function main() {
  const spheres = makeSpheres(24);
  return render(200, 150, spheres);
}
