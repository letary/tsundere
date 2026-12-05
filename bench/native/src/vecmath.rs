//! bench/vecmath.js / bench/typed/vecmath.ts: a Vec3 of f64 with small methods that return new
//! vectors (values here), agents steering toward their targets.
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
    fn length(self) -> f64 {
        self.dot(self).sqrt()
    }
}

struct Agent {
    pos: Vec3,
    vel: Vec3,
    target: Vec3,
}

fn random_vec(rand: &mut Rand, r: f64) -> Vec3 {
    let x = rand.next() * 2.0 * r - r;
    let y = rand.next() * 2.0 * r - r;
    Vec3::new(x, y, rand.next() * 2.0 * r - r)
}

fn make_agents(rand: &mut Rand, n: usize) -> Vec<Agent> {
    let mut agents = Vec::new();
    for _ in 0..n {
        let pos = random_vec(rand, 50.0);
        let target = random_vec(rand, 50.0);
        agents.push(Agent { pos, vel: Vec3::new(0.0, 0.0, 0.0), target });
    }
    agents
}

fn step(agents: &mut [Agent], dt: f64) -> f64 {
    let mut s = 0.0;
    for a in agents.iter_mut() {
        let to = a.target.sub(a.pos);
        let dist = to.length();
        let dir = to.scale(1.0 / (dist + 0.001));
        a.vel = a.vel.scale(0.98).add(dir.scale(20.0 * dt));
        a.pos = a.pos.add(a.vel.scale(dt));
        s += a.vel.dot(dir);
    }
    s
}

pub fn main() -> f64 {
    let mut rand = Rand::new(42);
    let mut agents = make_agents(&mut rand, black_box(1000));
    let mut total = 0.0;
    for _ in 0..black_box(600) {
        total += step(&mut agents, 0.016);
    }
    for a in &agents {
        total += a.pos.x + a.pos.y + a.pos.z;
    }
    total
}
