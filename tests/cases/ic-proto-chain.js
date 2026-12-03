// Caches that read past the receiver's shape (a method up the prototype chain, an add that
// meets no setter) against every change that voids them. Each read sits in a function called
// often enough to be cached before the change.

class A {
  who() {
    return "A.who";
  }
  deep() {
    return "A.deep";
  }
}
class B extends A {}
class C extends B {}

function who(o) {
  return o.who();
}
function deep(o) {
  return o.deep;
}

const c = new C();
const b = new B();
let log = [];
for (let i = 0; i < 4; i++) log.push(who(c), who(b));
print(log.join(" "));

// A prototype between the receiver and the holder gets the name: the nearer one wins.
B.prototype.who = function () {
  return "B.who";
};
print(who(c), who(b), who(new A()));

// The nearest prototype gets it.
C.prototype.who = function () {
  return "C.who";
};
print(who(c), who(b));

// The holder's method is replaced in place (no change of shape): the cache reads the slot.
for (let i = 0; i < 3; i++) deep(c);
A.prototype.deep = function () {
  return "A.deep2";
};
print(deep(c)(), deep(b)());

// The property is deleted from the nearer holders, one at a time.
delete C.prototype.who;
print(who(c));
delete B.prototype.who;
print(who(c), who(b));
delete A.prototype.who;
try {
  who(c);
} catch (e) {
  print(e instanceof TypeError);
}

// A holder whose properties outgrow its storage while a cache points into it.
class Wide {}
Wide.prototype.first = () => "first";
function first(o) {
  return o.first();
}
const w = new Wide();
for (let i = 0; i < 3; i++) first(w);
for (let i = 0; i < 40; i++) Wide.prototype["m" + i] = i;
print(first(w), w.m39);
Wide.prototype.first = () => "first again";
print(first(w));

// Static members up the chain of constructors.
class S1 {
  static make() {
    return "S1.make";
  }
}
class S2 extends S1 {}
class S3 extends S2 {}
function make(k) {
  return k.make();
}
for (let i = 0; i < 3; i++) make(S3);
print(make(S3), make(S2));
S2.make = () => "S2.make";
print(make(S3), make(S2), make(S1));
delete S2.make;
print(make(S3));

// An add that is cached, and a class whose prototype has a setter of that name: the setter runs.
class Plain {
  constructor(v) {
    this.v = v;
  }
  get twice() {
    return this.v * 2;
  }
}
class Guarded extends Plain {
  set v(x) {
    this._v = x + 1;
  }
  get v() {
    return this._v;
  }
}
let sum = 0;
for (let i = 0; i < 6; i++) {
  const o = i % 2 ? new Plain(i) : new Guarded(i);
  sum += o.twice;
  if (i === 5) print(Object.keys(o).join(","), Object.keys(new Guarded(1)).join(","));
}
print(sum);

// A function's `prototype` replaced: old instances keep the old chain, new ones get the new.
function F() {
  this.own = 1;
}
F.prototype.tag = function () {
  return "old";
};
function tag(o) {
  return o.tag();
}
const f1 = new F();
for (let i = 0; i < 3; i++) tag(f1);
F.prototype = {
  tag() {
    return "new";
  },
};
const f2 = new F();
print(tag(f1), tag(f2), tag(f1));

// Classes made and dropped in a loop: a prototype at the address of a dead one must not answer
// from the dead one's caches.
function round(n) {
  class T {
    constructor() {
      this.n = n;
    }
  }
  if (n % 2) {
    T.prototype.extra = 0;
    T.prototype.name = function () {
      return "odd" + this.n;
    };
  } else {
    T.prototype.name = function () {
      return "even" + this.n;
    };
  }
  class U extends T {}
  const u = new U();
  return u.name() + u.name();
}
log = [];
for (let i = 0; i < 8; i++) log.push(round(i));
print(log.join(" "));

// An object becomes a prototype after its own properties were cached on it.
function readX(o) {
  return o.x;
}
function P() {}
const shared = { x: 1 };
for (let i = 0; i < 3; i++) readX(shared);
P.prototype = shared;
const viaProto = new P();
print(readX(viaProto), readX(shared));
shared.x = 2;
print(readX(viaProto), readX(shared));
shared.y = 3;
viaProto.x = 10;
print(readX(viaProto), readX(shared), viaProto.y);
