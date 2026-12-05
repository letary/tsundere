//! bench/classes.js: shapes behind a trait object (the JS's polymorphic calls through a base
//! class), a base step a shape extends (`super.step`), 2-vectors as values.
use std::hint::black_box;

#[derive(Clone, Copy)]
struct Vec2 {
    x: f64,
    y: f64,
}

impl Vec2 {
    fn add(self, o: Vec2) -> Vec2 {
        Vec2 { x: self.x + o.x, y: self.y + o.y }
    }
    fn scale(self, k: f64) -> Vec2 {
        Vec2 { x: self.x * k, y: self.y * k }
    }
    fn length_sq(self) -> f64 {
        self.x * self.x + self.y * self.y
    }
}

/// What every shape has: the JS's `Shape`.
struct Base {
    pos: Vec2,
    vel: Vec2,
}

impl Base {
    fn new(pos: Vec2) -> Base {
        Base { pos, vel: Vec2 { x: 0.25, y: -0.125 } }
    }
    fn step(&mut self, dt: f64) {
        self.pos = self.pos.add(self.vel.scale(dt));
    }
}

trait Shape {
    fn base(&self) -> &Base;
    fn area(&self) -> f64;
    fn step(&mut self, dt: f64);
    fn weight(&self) -> f64 {
        self.area() + self.base().pos.length_sq() * 0.001
    }
}

struct Circle {
    base: Base,
    r: f64,
}

impl Shape for Circle {
    fn base(&self) -> &Base {
        &self.base
    }
    fn area(&self) -> f64 {
        3.141592653589793 * self.r * self.r
    }
    fn step(&mut self, dt: f64) {
        self.base.step(dt);
    }
}

struct Rect {
    base: Base,
    w: f64,
    h: f64,
}

impl Shape for Rect {
    fn base(&self) -> &Base {
        &self.base
    }
    fn area(&self) -> f64 {
        self.w * self.h
    }
    fn step(&mut self, dt: f64) {
        self.base.step(dt);
        self.w += dt * 0.01;
    }
}

pub fn main() -> f64 {
    let mut shapes: Vec<Box<dyn Shape>> = Vec::new();
    for i in 0..black_box(400) {
        let p = Vec2 { x: (i % 17) as f64, y: (i % 29) as f64 };
        if i % 3 == 0 {
            shapes.push(Box::new(Rect { base: Base::new(p), w: (1 + i % 5) as f64, h: (2 + i % 7) as f64 }));
        } else {
            shapes.push(Box::new(Circle { base: Base::new(p), r: (1 + i % 4) as f64 }));
        }
    }
    let mut total = 0.0;
    for _ in 0..black_box(3000) {
        for s in shapes.iter_mut() {
            s.step(0.016);
            total += s.weight();
        }
    }
    total
}
