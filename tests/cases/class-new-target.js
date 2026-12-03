// new.target in class constructors: the class `new` named, also in the parent's constructor that
// super() runs; abstract-style checks built on it.
class Shape {
  constructor() {
    if (new.target === Shape) throw new TypeError("Shape is abstract");
    this.kind = new.target.name;
  }
}
class Circle extends Shape {}
class Square extends Shape {
  constructor() {
    super();
    this.own = new.target === Square;
  }
}
try {
  new Shape();
} catch (e) {
  print(e.name, e.message);
}
const sq = new Square();
print(new Circle().kind, sq.kind, sq.own);

// a function that works with and without `new`
function Flexible(x) {
  if (!new.target) return new Flexible(x);
  this.x = x;
}
print(Flexible(3).x, new Flexible(4).x, Flexible(5) instanceof Flexible);

// new.target of a bound class is the class
class T {
  constructor() {
    this.t = new.target === T;
  }
}
const BT = T.bind(null);
print(new BT().t);
