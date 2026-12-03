// `new` on ordinary functions: the object inherits from `F.prototype`; a constructor that
// returns an object gives that object instead; `instanceof`; `new.target`.
function Point(x, y) {
  this.x = x;
  this.y = y;
}
Point.prototype.norm2 = function () {
  return this.x * this.x + this.y * this.y;
};
const p = new Point(3, 4);
print(p.x, p.y, p.norm2(), p instanceof Point, p.constructor === Point);

// methods added to the prototype later are seen by objects made earlier
Point.prototype.sum = function () {
  return this.x + this.y;
};
print(p.sum());

// a returned object replaces `this`; a returned primitive does not
function Obj() {
  this.a = 1;
  return { b: 2 };
}
function Prim() {
  this.a = 1;
  return 5;
}
const o1 = new Obj();
const o2 = new Prim();
print(o1.a, o1.b, o1 instanceof Obj, o2.a, o2 instanceof Prim);

// a replaced prototype is the one new objects get
function Animal() {}
const before = new Animal();
Animal.prototype = { speak() { return "..."; } };
const after = new Animal();
print(before instanceof Animal, after instanceof Animal, after.speak());

// prototype chains through functions three levels deep
function A() {
  this.level = "a";
}
A.prototype.who = function () {
  return "A:" + this.level;
};
function B() {
  this.level = "b";
}
B.prototype = new A();
B.prototype.extra = function () {
  return "B-extra";
};
function C() {
  this.level = "c";
}
C.prototype = new B();
const c = new C();
print(c.who(), c.extra(), c instanceof A, c instanceof B, c instanceof C, new A() instanceof C);

// new.target: the function under `new`, undefined in a plain call
function Target() {
  return { t: new.target === Target, u: new.target === undefined };
}
const viaNew = new Target();
const viaCall = Target();
print(viaNew.t, viaNew.u, viaCall.t, viaCall.u);

// arguments are evaluated before the constructor runs, in order
const log = [];
function Rec(a, b) {
  log.push("ctor " + a + b);
}
function arg(v) {
  log.push("arg " + v);
  return v;
}
new Rec(arg(1), arg(2));
print(log.join(", "));

// not constructors: arrows, methods, non-functions (V8's message names the expression, the VM
// the value: exc-message-callee.js)
const tries = [() => 1, { m() {} }.m, 5, "s", {}];
for (let i = 0; i < tries.length; i++) {
  try {
    new tries[i]();
    print("constructed");
  } catch (e) {
    print(e.name, e.message.indexOf("is not a constructor") > 0);
  }
}

// instanceof with a function on the right: primitives are never instances
print(1 instanceof Point, "s" instanceof Point, null instanceof Point);
const noProto = () => 1;
try {
  print({} instanceof noProto);
} catch (e) {
  print(e.name, e.message);
}

// a constructor called often: the instances share their shape
let total = 0;
for (let i = 0; i < 1000; i++) {
  const q = new Point(i, 1);
  total += q.sum();
}
print(total);
