// bench/raysphere.js with declared types: Vec3 and Sphere are classes with typed fields, the methods and
// functions declare their parameters and results. Every operation still makes a new vector.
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
  cross(o: Vec3): Vec3 {
    return new Vec3(this.y * o.z - this.z * o.y, this.z * o.x - this.x * o.z, this.x * o.y - this.y * o.x);
  }
  normalize(): Vec3 {
    const l: f64 = Math.sqrt(this.dot(this));
    return l > 0 ? this.scale(1 / l) : new Vec3(0, 0, 0);
  }
}

class Sphere {
  center: Vec3;
  radius: f64 = 0;
  constructor(center: Vec3, radius: number) {
    this.center = center;
    this.radius = radius;
  }
}

// Park-Miller: every value exact in a double, so every engine draws the same numbers.
let seed: f64 = 11;
function rand(): f64 {
  seed = (seed * 16807) % 2147483647;
  return seed / 2147483647;
}

function makeSpheres(n: i32): Sphere[] {
  const spheres: Sphere[] = [];
  for (let i: i32 = 0; i < n; i++) {
    const c = new Vec3(rand() * 8 - 4, rand() * 6 - 3, rand() * 6 + 2);
    spheres.push(new Sphere(c, 0.3 + rand() * 0.7));
  }
  return spheres;
}

// The distance along the ray to the sphere's nearer surface in front, or -1.
function intersect(origin: Vec3, dir: Vec3, s: Sphere): f64 {
  const oc: Vec3 = origin.sub(s.center);
  const b: f64 = oc.dot(dir);
  const c: f64 = oc.dot(oc) - s.radius * s.radius;
  const disc: f64 = b * b - c;
  if (disc < 0) return -1;
  const sq: f64 = Math.sqrt(disc);
  const t0: f64 = -b - sq;
  if (t0 > 0.0001) return t0;
  const t1: f64 = -b + sq;
  return t1 > 0.0001 ? t1 : -1;
}

function render(w: i32, h: i32, spheres: Sphere[]): f64 {
  const eye = new Vec3(0, 0, -5);
  const forward = new Vec3(0, 0, 1);
  const worldUp = new Vec3(0, 1, 0);
  const right: Vec3 = forward.cross(worldUp).normalize();
  const up: Vec3 = right.cross(forward);
  const light: Vec3 = new Vec3(-1, 2, -1.5).normalize();
  const aspect: f64 = h / w;
  const count: i32 = spheres.length;
  let sum: f64 = 0;
  for (let y: i32 = 0; y < h; y++) {
    for (let x: i32 = 0; x < w; x++) {
      const u: f64 = (2 * x + 1) / w - 1;
      const v: f64 = (1 - (2 * y + 1) / h) * aspect;
      const dir: Vec3 = forward.add(right.scale(u)).add(up.scale(v)).normalize();
      let best: f64 = 1e30;
      let hit: i32 = -1;
      for (let i: i32 = 0; i < count; i++) {
        const t: f64 = intersect(eye, dir, spheres[i]);
        if (t > 0 && t < best) {
          best = t;
          hit = i;
        }
      }
      if (hit >= 0) {
        const p: Vec3 = eye.add(dir.scale(best));
        const n: Vec3 = p.sub(spheres[hit].center).normalize();
        const tangent: Vec3 = n.cross(worldUp).normalize();
        const diffuse: f64 = Math.max(0, n.dot(light));
        const a: f64 = tangent.dot(dir);
        sum += diffuse + 0.25 * a * a + hit * 0.001;
      } else {
        sum += 0.1 * v;
      }
    }
  }
  return sum;
}

function main() {
  const spheres: Sphere[] = makeSpheres(24);
  return render(200, 150, spheres);
}
