//! bench/particles.js / bench/typed/particles.ts: particles of a position, a velocity and a mass,
//! integrated in place.
use crate::Rand;
use std::hint::black_box;

struct Vec3 {
    x: f64,
    y: f64,
    z: f64,
}

struct Particle {
    pos: Vec3,
    vel: Vec3,
    mass: f64,
}

fn make_particles(rand: &mut Rand, n: usize) -> Vec<Particle> {
    let mut ps = Vec::new();
    for _ in 0..n {
        let pos = Vec3 { x: rand.next() * 20.0 - 10.0, y: rand.next() * 10.0, z: rand.next() * 20.0 - 10.0 };
        let vel = Vec3 { x: rand.next() * 2.0 - 1.0, y: rand.next() * 2.0 - 1.0, z: rand.next() * 2.0 - 1.0 };
        ps.push(Particle { pos, vel, mass: 0.5 + rand.next() });
    }
    ps
}

fn simulate(ps: &mut [Particle], frames: i32, dt: f64) {
    let gy = -9.81;
    let drag = 0.1;
    let pull = 40.0;
    for f in 0..frames {
        // The attractor sweeps back and forth along x.
        let ax = 10.0 * ((f % 100) as f64 / 50.0 - 1.0);
        let ay = 5.0;
        let az = 0.0;
        for p in ps.iter_mut() {
            let (pos, vel) = (&mut p.pos, &mut p.vel);
            let dx = ax - pos.x;
            let dy = ay - pos.y;
            let dz = az - pos.z;
            let d2 = dx * dx + dy * dy + dz * dz + 1.0;
            let k = pull / (d2 * d2.sqrt());
            let im = 1.0 / p.mass;
            let fx = dx * k - drag * vel.x;
            let fy = dy * k - drag * vel.y;
            let fz = dz * k - drag * vel.z;
            vel.x += fx * im * dt;
            vel.y += (fy * im + gy) * dt;
            vel.z += fz * im * dt;
            pos.x += vel.x * dt;
            pos.y += vel.y * dt;
            pos.z += vel.z * dt;
            if pos.y < 0.0 {
                pos.y = -pos.y;
                vel.y = -vel.y * 0.8;
            }
        }
    }
}

pub fn main() -> f64 {
    let mut rand = Rand::new(7);
    let mut ps = make_particles(&mut rand, black_box(4000));
    simulate(&mut ps, black_box(500), 0.01);
    let mut sum = 0.0;
    for p in &ps {
        sum += p.pos.x + p.pos.y + p.pos.z;
    }
    sum
}
