//! bench/nbody.js / bench/typed/nbody.ts: bodies of two vectors and a mass, the force loop through
//! vector values made per operation (which here are values in registers).
use std::hint::black_box;

#[derive(Clone, Copy)]
struct Vec3 {
    x: f64,
    y: f64,
    z: f64,
}

struct Body {
    pos: Vec3,
    vel: Vec3,
    mass: f64,
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3 { x, y, z }
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    v(a.x - b.x, a.y - b.y, a.z - b.z)
}

fn scale(a: Vec3, k: f64) -> Vec3 {
    v(a.x * k, a.y * k, a.z * k)
}

fn body(x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64) -> Body {
    Body { pos: v(x, y, z), vel: v(vx, vy, vz), mass }
}

fn make_bodies() -> Vec<Body> {
    const PI: f64 = 3.141592653589793;
    let solar_mass = 4.0 * PI * PI;
    let days = 365.24;
    vec![
        body(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, solar_mass),
        body(
            4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
            1.66007664274403694e-03 * days, 7.69901118419740425e-03 * days, -6.90460016972063023e-05 * days,
            9.54791938424326609e-04 * solar_mass,
        ),
        body(
            8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
            -2.76742510726862411e-03 * days, 4.99852801234917238e-03 * days, 2.30417297573763929e-05 * days,
            2.85885980666130812e-04 * solar_mass,
        ),
        body(
            1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
            2.96460137564761618e-03 * days, 2.37847173959480950e-03 * days, -2.96589568540237556e-05 * days,
            4.36624404335156298e-05 * solar_mass,
        ),
        body(
            1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
            2.68067772490389322e-03 * days, 1.62824170038242295e-03 * days, -9.51592254519715870e-05 * days,
            5.15138902046611451e-05 * solar_mass,
        ),
    ]
}

fn advance(bodies: &mut [Body], dt: f64) {
    let n = bodies.len();
    for i in 0..n {
        for j in i + 1..n {
            let (left, right) = bodies.split_at_mut(j);
            let (bi, bj) = (&mut left[i], &mut right[0]);
            let d = sub(bi.pos, bj.pos);
            let dist2 = d.x * d.x + d.y * d.y + d.z * d.z;
            let mag = dt / (dist2 * dist2.sqrt());
            let di = scale(d, bj.mass * mag);
            let dj = scale(d, bi.mass * mag);
            bi.vel = sub(bi.vel, di);
            bj.vel = v(bj.vel.x + dj.x, bj.vel.y + dj.y, bj.vel.z + dj.z);
        }
    }
    for b in bodies.iter_mut() {
        let step = scale(b.vel, dt);
        b.pos.x += step.x;
        b.pos.y += step.y;
        b.pos.z += step.z;
    }
}

fn energy(bodies: &[Body]) -> f64 {
    let mut e = 0.0;
    for (i, bi) in bodies.iter().enumerate() {
        let v = bi.vel;
        e += 0.5 * bi.mass * (v.x * v.x + v.y * v.y + v.z * v.z);
        for bj in &bodies[i + 1..] {
            let d = sub(bi.pos, bj.pos);
            e -= (bi.mass * bj.mass) / (d.x * d.x + d.y * d.y + d.z * d.z).sqrt();
        }
    }
    e
}

pub fn main() -> f64 {
    let mut bodies = make_bodies();
    for _ in 0..black_box(100000) {
        advance(&mut bodies, 0.01);
    }
    energy(&bodies)
}
