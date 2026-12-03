// Object-oriented code the way an app writes it: classes with methods and getters, inheritance
// with `super`, polymorphic calls through a base type, short-lived instances.
class Vec2 {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  add(o) {
    return new Vec2(this.x + o.x, this.y + o.y);
  }
  scale(k) {
    return new Vec2(this.x * k, this.y * k);
  }
  get lengthSq() {
    return this.x * this.x + this.y * this.y;
  }
}

class Shape {
  constructor(pos) {
    this.pos = pos;
    this.vel = new Vec2(0.25, -0.125);
  }
  area() {
    return 0;
  }
  step(dt) {
    this.pos = this.pos.add(this.vel.scale(dt));
  }
  weight() {
    return this.area() + this.pos.lengthSq * 0.001;
  }
}

class Circle extends Shape {
  constructor(pos, r) {
    super(pos);
    this.r = r;
  }
  area() {
    return 3.141592653589793 * this.r * this.r;
  }
}

class Rect extends Shape {
  constructor(pos, w, h) {
    super(pos);
    this.w = w;
    this.h = h;
  }
  area() {
    return this.w * this.h;
  }
  step(dt) {
    super.step(dt);
    this.w += dt * 0.01;
  }
}

function main() {
  const shapes = [];
  for (let i = 0; i < 400; i++) {
    const p = new Vec2(i % 17, i % 29);
    shapes.push(i % 3 === 0 ? new Rect(p, 1 + (i % 5), 2 + (i % 7)) : new Circle(p, 1 + (i % 4)));
  }
  let total = 0;
  for (let frame = 0; frame < 3000; frame++) {
    for (let i = 0; i < shapes.length; i++) {
      const s = shapes[i];
      s.step(0.016);
      total += s.weight();
    }
  }
  return total;
}
