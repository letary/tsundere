//! bench/mat4struct.js / bench/typed/mat4struct.ts: the same scene with matrices of 16 f64 and
//! Vec3 points as values; `mul` and `transform` return new values.
use crate::Rand;
use std::hint::black_box;

#[derive(Clone, Copy)]
struct Vec3 {
    x: f64,
    y: f64,
    z: f64,
}

/// Column-major: m[0..4] the first column.
#[derive(Clone, Copy)]
struct Mat4 {
    m: [f64; 16],
}

impl Mat4 {
    /// self * b
    fn mul(&self, b: &Mat4) -> Mat4 {
        let (a, b) = (&self.m, &b.m);
        let mut m = [0.0; 16];
        for col in 0..4 {
            for row in 0..4 {
                m[col * 4 + row] = b[col * 4] * a[row] + b[col * 4 + 1] * a[4 + row] + b[col * 4 + 2] * a[8 + row] + b[col * 4 + 3] * a[12 + row];
            }
        }
        Mat4 { m }
    }

    /// The point p transformed, divided by w.
    fn transform(&self, p: Vec3) -> Vec3 {
        let m = &self.m;
        let w = m[3] * p.x + m[7] * p.y + m[11] * p.z + m[15];
        Vec3 {
            x: (m[0] * p.x + m[4] * p.y + m[8] * p.z + m[12]) / w,
            y: (m[1] * p.x + m[5] * p.y + m[9] * p.z + m[13]) / w,
            z: (m[2] * p.x + m[6] * p.y + m[10] * p.z + m[14]) / w,
        }
    }
}

fn rotation_y(t: f64, k: f64, tx: f64, ty: f64, tz: f64) -> Mat4 {
    let c = (1.0 - t * t) / (1.0 + t * t);
    let s = (2.0 * t) / (1.0 + t * t);
    Mat4 { m: [c * k, 0.0, -s * k, 0.0, 0.0, k, 0.0, 0.0, s * k, 0.0, c * k, 0.0, tx, ty, tz, 1.0] }
}

fn rotation_x(t: f64) -> Mat4 {
    let c = (1.0 - t * t) / (1.0 + t * t);
    let s = (2.0 * t) / (1.0 + t * t);
    Mat4 { m: [1.0, 0.0, 0.0, 0.0, 0.0, c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0] }
}

pub fn main() -> f64 {
    let mut rand = Rand::new(3);
    let nodes = black_box(255);
    let points = black_box(16);
    let mut locals = Vec::new();
    let mut world = Vec::new();
    for _ in 0..nodes {
        let (t, k) = (rand.next() - 0.5, 0.9 + rand.next() * 0.2);
        let (tx, ty) = (rand.next() * 2.0 - 1.0, rand.next() * 2.0 - 1.0);
        let m = rotation_y(t, k, tx, ty, rand.next() * 2.0 - 1.0);
        locals.push(m.mul(&rotation_x(rand.next() - 0.5)));
        world.push(m);
    }
    let mut pts = Vec::new();
    for _ in 0..points {
        let x = rand.next() * 2.0 - 1.0;
        let y = rand.next() * 2.0 - 1.0;
        pts.push(Vec3 { x, y, z: rand.next() * 2.0 - 1.0 });
    }
    let mut sum = 0.0;
    for frame in 0..black_box(400) {
        world[0] = rotation_y(frame as f64 * 0.005, 1.0, 0.0, 0.0, 0.0);
        for i in 1..nodes {
            world[i] = world[(i - 1) >> 1].mul(&locals[i]);
        }
        for m in &world {
            for p in &pts {
                let r = m.transform(*p);
                sum += r.x + r.y + r.z;
            }
        }
    }
    sum
}
