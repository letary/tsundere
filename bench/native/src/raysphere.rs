//! bench/raysphere.js / bench/typed/raysphere.ts: a camera's rays against spheres, the nearest hit
//! shaded; vectors are values.
use crate::Rand;
use std::hint::black_box;

#[derive(Clone, Copy)]
struct Vec3 {
    x: f64,
    y: f64,
    z: f64,
}

impl Vec3 {
    fn new(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    fn scale(self, k: f64) -> Vec3 {
        Vec3::new(self.x * k, self.y * k, self.z * k)
    }
    fn dot(self, o: Vec3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    fn normalize(self) -> Vec3 {
        let l = self.dot(self).sqrt();
        if l > 0.0 { self.scale(1.0 / l) } else { Vec3::new(0.0, 0.0, 0.0) }
    }
}

struct Sphere {
    center: Vec3,
    radius: f64,
}

fn make_spheres(rand: &mut Rand, n: usize) -> Vec<Sphere> {
    let mut spheres = Vec::new();
    for _ in 0..n {
        let x = rand.next() * 8.0 - 4.0;
        let y = rand.next() * 6.0 - 3.0;
        let center = Vec3::new(x, y, rand.next() * 6.0 + 2.0);
        spheres.push(Sphere { center, radius: 0.3 + rand.next() * 0.7 });
    }
    spheres
}

/// The distance along the ray to the sphere's nearer surface in front, or -1.
fn intersect(origin: Vec3, dir: Vec3, s: &Sphere) -> f64 {
    let oc = origin.sub(s.center);
    let b = oc.dot(dir);
    let c = oc.dot(oc) - s.radius * s.radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return -1.0;
    }
    let sq = disc.sqrt();
    let t0 = -b - sq;
    if t0 > 0.0001 {
        return t0;
    }
    let t1 = -b + sq;
    if t1 > 0.0001 { t1 } else { -1.0 }
}

fn render(w: i32, h: i32, spheres: &[Sphere]) -> f64 {
    let eye = Vec3::new(0.0, 0.0, -5.0);
    let forward = Vec3::new(0.0, 0.0, 1.0);
    let world_up = Vec3::new(0.0, 1.0, 0.0);
    let right = forward.cross(world_up).normalize();
    let up = right.cross(forward);
    let light = Vec3::new(-1.0, 2.0, -1.5).normalize();
    let aspect = h as f64 / w as f64;
    let mut sum = 0.0;
    for y in 0..h {
        for x in 0..w {
            let u = (2 * x + 1) as f64 / w as f64 - 1.0;
            let v = (1.0 - (2 * y + 1) as f64 / h as f64) * aspect;
            let dir = forward.add(right.scale(u)).add(up.scale(v)).normalize();
            let mut best = 1e30;
            let mut hit = -1;
            for (i, s) in spheres.iter().enumerate() {
                let t = intersect(eye, dir, s);
                if t > 0.0 && t < best {
                    best = t;
                    hit = i as i32;
                }
            }
            if hit >= 0 {
                let p = eye.add(dir.scale(best));
                let n = p.sub(spheres[hit as usize].center).normalize();
                let tangent = n.cross(world_up).normalize();
                let diffuse = f64::max(0.0, n.dot(light));
                let a = tangent.dot(dir);
                sum += diffuse + 0.25 * a * a + hit as f64 * 0.001;
            } else {
                sum += 0.1 * v;
            }
        }
    }
    sum
}

pub fn main() -> f64 {
    let mut rand = Rand::new(11);
    let spheres = make_spheres(&mut rand, black_box(24));
    render(black_box(200), black_box(150), &spheres)
}
