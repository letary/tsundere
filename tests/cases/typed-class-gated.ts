// Typed values flow out of class instances through gates; a typed local inside a method is fine.
class Body {
  x = 1.5;
  vx = 0.25;
  step(dt) {
    const x: f64 = f64(this.x);
    const v: f64 = f64(this.vx);
    this.x = x + v * f64(dt);
    return this;
  }
}
function energy(m: f64, v: f64): f64 {
  return 0.5 * m * v * v;
}
const b = new Body();
for (let i = 0; i < 4; i++) b.step(2);
print(b.x, energy(f64(b.x), f64(b.vx)));
