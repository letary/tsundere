// `super(...)` and `new.target` in arrow functions: the enclosing constructor's (or function's).
class P {
  constructor(x) {
    this.x = x;
    print("P", new.target.name, x);
  }
}
class Q extends P {
  f = this.x + 1;
  constructor() {
    const go = (v) => super(v);
    go(7);
    // A second call constructs the parent again, then fails to bind `this`; the fields ran once.
    try {
      go(8);
    } catch (e) {
      print(e.constructor.name, e.message);
    }
    print(this.x, this.f);
  }
}
new Q();

// Nested arrows, an arrow called later in the constructor, an arrow that returns `this`.
class R extends P {
  constructor() {
    (() => {
      (() => super(3))();
    })();
    const self = (() => this)();
    print("R", this.x, self === this);
  }
}
new R();

// The parent is the constructor's prototype when `super(...)` runs.
class S extends P {
  constructor() {
    const call = () => super("s");
    Object.setPrototypeOf(S, class Other {
      constructor(x) {
        this.other = x;
      }
    });
    call();
    print("S", this.other, this.x);
  }
}
new S();

// `this` before the arrow's `super(...)`.
class T extends P {
  constructor() {
    const call = () => super(1);
    try {
      this.x;
    } catch (e) {
      print(e.constructor.name);
    }
    call();
  }
}
new T();

// `new.target` through arrows.
function F() {
  return (() => (() => new.target)())();
}
print(F() === undefined, new F() === F);
class G {
  constructor() {
    this.t = (() => new.target)();
  }
  m() {
    return (() => new.target)();
  }
  static s() {
    return new.target;
  }
}
print(new G().t === G, new G().m(), G.s());
class H extends G {}
print(new H().t === H);
async function af() {
  return (async () => new.target)();
}
af().then((v) => print("async", v));

// `super(...)` inside a `try` in an arrow, and a derived constructor's `return` inside a
// `try`: its check is not caught by the constructor's own `catch`.
class U extends class {} {
  constructor() {
    const f = () => super();
    try {
      return 0;
    } catch (e) {
      f();
    }
  }
}
try {
  new U();
} catch (e) {
  print(e.constructor.name, e.message);
}
class V extends class {} {
  constructor() {
    try {
      super();
      return 1;
    } finally {
      print("finally ran");
    }
  }
}
try {
  new V();
} catch (e) {
  print(e.constructor.name);
}
