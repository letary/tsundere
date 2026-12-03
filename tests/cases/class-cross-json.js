// Class instances through JSON.stringify: own fields only (methods and getters are on the
// prototype), toJSON found on the prototype and called with the key, nested instances, inherited
// toJSON, a replacer and indentation on top.
class Vec {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  get len() {
    return Math.hypot(this.x, this.y);
  }
  scale(k) {
    return new Vec(this.x * k, this.y * k);
  }
}
class Stamp {
  constructor(t) {
    this.t = t;
    this.secret = "s";
  }
  toJSON(key) {
    return `${key || "root"}@${this.t}`;
  }
}
class Shape {
  kind = "shape";
  constructor(at) {
    this.at = at;
  }
}
class Circle extends Shape {
  r = 1;
  toJSON() {
    return { kind: "circle", at: this.at, r: this.r };
  }
}
class Big extends Circle {
  r = 10;
}
print(JSON.stringify(new Vec(3, 4)), JSON.stringify(new Vec(1, 2).scale(2)));
print(JSON.stringify(new Stamp(5)), JSON.stringify({ when: new Stamp(6), list: [new Stamp(7)] }));
print(JSON.stringify(new Shape(new Vec(0, 1))), JSON.stringify(new Big(new Vec(1, 1))));
print(JSON.stringify([new Vec(1, 0)], (k, v) => (k === "y" ? undefined : v)), JSON.stringify(new Vec(1, 2), ["y"]));
print(JSON.stringify({ v: new Vec(5, 6) }, null, 2));
const parsed = JSON.parse(JSON.stringify(new Circle(new Vec(2, 3))));
print(parsed.kind, parsed.at.x, parsed instanceof Circle, Object.keys(parsed).join());
