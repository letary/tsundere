//! bench/mat4.js / bench/typed/mat4.ts: column-major 4x4 matrices and points stored as floats,
//! computed in doubles and rounded at each store, as a store into a Float32Array rounds.
use crate::Rand;
use std::hint::black_box;

type Mat = [f32; 16];

fn rotation_y(out: &mut Mat, t: f64, k: f64, tx: f64, ty: f64, tz: f64) {
    // cos and sin of the angle whose half-tangent is t.
    let c = (1.0 - t * t) / (1.0 + t * t);
    let s = (2.0 * t) / (1.0 + t * t);
    *out = [
        (c * k) as f32, 0.0, (-s * k) as f32, 0.0,
        0.0, k as f32, 0.0, 0.0,
        (s * k) as f32, 0.0, (c * k) as f32, 0.0,
        tx as f32, ty as f32, tz as f32, 1.0,
    ];
}

fn rotation_x(out: &mut Mat, t: f64) {
    let c = (1.0 - t * t) / (1.0 + t * t);
    let s = (2.0 * t) / (1.0 + t * t);
    *out = [
        1.0, 0.0, 0.0, 0.0,
        0.0, c as f32, s as f32, 0.0,
        0.0, -s as f32, c as f32, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ];
}

/// a * b (gl-matrix's mat4.multiply).
fn multiply(a: &Mat, b: &Mat) -> Mat {
    let a = a.map(|x| x as f64);
    let mut out = [0.0f32; 16];
    for col in 0..4 {
        let (b0, b1, b2, b3) = (b[col * 4] as f64, b[col * 4 + 1] as f64, b[col * 4 + 2] as f64, b[col * 4 + 3] as f64);
        for row in 0..4 {
            out[col * 4 + row] = (b0 * a[row] + b1 * a[4 + row] + b2 * a[8 + row] + b3 * a[12 + row]) as f32;
        }
    }
    out
}

/// The points (x, y, z, packed) transformed by m into out, divided by w; the sum of the
/// coordinates.
fn transform_points(out: &mut [f32], m: &Mat, pts: &[f32]) -> f64 {
    let m = m.map(|x| x as f64);
    let mut s = 0.0;
    for (o, p) in out.chunks_exact_mut(3).zip(pts.chunks_exact(3)) {
        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
        let w = m[3] * x + m[7] * y + m[11] * z + m[15];
        let rx = (m[0] * x + m[4] * y + m[8] * z + m[12]) / w;
        let ry = (m[1] * x + m[5] * y + m[9] * z + m[13]) / w;
        let rz = (m[2] * x + m[6] * y + m[10] * z + m[14]) / w;
        o[0] = rx as f32;
        o[1] = ry as f32;
        o[2] = rz as f32;
        s += rx + ry + rz;
    }
    s
}

pub fn main() -> f64 {
    let mut rand = Rand::new(3);
    let nodes = black_box(255);
    let points = black_box(16);
    let mut locals: Vec<Mat> = Vec::new();
    let mut world: Vec<Mat> = Vec::new();
    let mut tilt = [0.0; 16];
    for _ in 0..nodes {
        let mut m = [0.0; 16];
        let (t, k) = (rand.next() - 0.5, 0.9 + rand.next() * 0.2);
        let (tx, ty) = (rand.next() * 2.0 - 1.0, rand.next() * 2.0 - 1.0);
        rotation_y(&mut m, t, k, tx, ty, rand.next() * 2.0 - 1.0);
        rotation_x(&mut tilt, rand.next() - 0.5);
        locals.push(multiply(&m, &tilt));
        world.push([0.0; 16]);
    }
    let pts: Vec<f32> = (0..points * 3).map(|_| (rand.next() * 2.0 - 1.0) as f32).collect();
    let mut out = vec![0.0f32; points * 3];
    let mut sum = 0.0;
    for frame in 0..black_box(400) {
        rotation_y(&mut world[0], frame as f64 * 0.005, 1.0, 0.0, 0.0, 0.0);
        for i in 1..nodes {
            world[i] = multiply(&world[(i - 1) >> 1], &locals[i]);
        }
        for m in &world {
            sum += transform_points(&mut out, m, &pts);
        }
    }
    sum
}
