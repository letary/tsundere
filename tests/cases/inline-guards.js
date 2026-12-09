// @env: TSUN_INLINE_OWN=2
// The guards of inlined bodies (interp/guards.rs) miss wherever the call or the read as written
// would run another function, and the call or the read runs then; they pass for any closure of
// the function the body is (`TSUN_INLINE_OWN=2` names the first class's member of each name, so
// a subclass's or another class's members are wrong guesses). A subclass's override, a method
// replaced on the prototype in the middle of a loop and on an instance, a getter redefined with
// defineProperty on the prototype and on an instance, a receiver of another class with a member
// of the name, the same function put on another class's prototype, a bound function, a proxy of
// the receiver, a prototype swapped, a getter replaced by a data property.
class A {
  constructor(v) {
    this.v = v;
  }
  m(k) {
    return this.v + k;
  }
  get g() {
    return this.v * 10;
  }
}
class B extends A {
  m(k) {
    return this.v - k;
  }
  get g() {
    return -this.v;
  }
}
class C {
  constructor(v) {
    this.v = v;
  }
  m(k) {
    return "C" + this.v + k;
  }
  get g() {
    return "Cg" + this.v;
  }
}

function calls(xs) {
  const out = [];
  for (const x of xs) out.push(x.m(1), x.g);
  return out.join(" ");
}
print(calls([new A(1), new B(2), new C(3), new A(4)]));

// Subclasses that inherit the method and the getter, in other shapes: the guards pass for them
// too (a getter's guard of several shapes asks the shared cache).
class A2 extends A {
  constructor(v) {
    super(v);
    this.extra = 1;
  }
}
class A3 extends A2 {
  constructor(v) {
    super(v);
    this.more = 2;
  }
}
const mixed = [new A(1), new A2(2), new A3(3), new A2(4), new A(5), new B(6)];
const acc = [];
for (let r = 0; r < 3; r++) for (const x of mixed) acc.push(x.g + x.m(r));
print(acc.join(" "));

// The method replaced on the prototype in the middle of a loop, then put back.
function loop(a, n) {
  const out = [];
  const old = A.prototype.m;
  for (let i = 0; i < n; i++) {
    if (i === 2) A.prototype.m = function (k) { return "new" + (this.v + k); };
    if (i === 4) A.prototype.m = old;
    out.push(a.m(i));
  }
  return out.join(" ");
}
print(loop(new A(5), 6));

// On an instance: an own property is read first.
const own = new A(7);
print(own.m(1));
own.m = (k) => "own" + k;
print(own.m(1));
delete own.m;
print(own.m(1));

// The getter redefined on the prototype, then on an instance, then a data property.
const ga = new A(2);
const gets = [];
for (let i = 0; i < 6; i++) {
  if (i === 2) Object.defineProperty(A.prototype, "g", { get() { return "redefined" + this.v; }, configurable: true });
  if (i === 3) Object.defineProperty(ga, "g", { get() { return "own" + this.v; }, configurable: true });
  if (i === 4) Object.defineProperty(ga, "g", { value: "data", configurable: true });
  if (i === 5) delete ga.g;
  gets.push(ga.g);
}
print(gets.join(" "));
// Back to the class's own getter, through its descriptor: the same function again.
Object.defineProperty(A.prototype, "g", Object.getOwnPropertyDescriptor(B.prototype, "g"));
print(new A(3).g);

// The same function on another class's prototype: the guard passes, `this` is that class's.
class D {
  constructor(v) {
    this.v = v;
  }
}
D.prototype.m = Object.getOwnPropertyDescriptor(B.prototype, "m").value;
print(new D(10).m(3));

// A bound function, a proxy of the receiver, a prototype swapped mid-loop.
const bound = new A(1);
bound.m = A.prototype.m.bind(new A(100));
print(bound.m(1));
const target = new A(6);
const px = new Proxy(target, {
  get(t, k, r) {
    return k === "v" ? 60 : Reflect.get(t, k, r);
  },
});
print(px.m(1), px.g);
const swap = new A(8);
const seen = [];
for (let i = 0; i < 4; i++) {
  if (i === 2) Object.setPrototypeOf(swap, C.prototype);
  seen.push(swap.m(1), swap.g);
}
print(seen.join(" "));
