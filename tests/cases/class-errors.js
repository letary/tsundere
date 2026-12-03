// What classes raise: `this` before `super()`, `super()` twice, a derived constructor that
// returns a primitive or never calls `super()`, a heritage that is not a constructor, a class
// called without `new`, a write to a getter-only accessor.
function attempt(label, f, nameOnly) {
  try {
    f();
    print(label, "ok");
  } catch (e) {
    print(label, e.name, nameOnly ? "" : e.message);
  }
}

class Base {
  constructor() {
    this.b = 1;
  }
}
attempt("this before super", () => {
  class C extends Base {
    constructor() {
      this.x = 1;
      super();
    }
  }
  new C();
});
attempt("super twice", () => {
  class C extends Base {
    constructor() {
      super();
      super();
    }
  }
  new C();
});
attempt("no super", () => {
  class C extends Base {
    constructor() {}
  }
  new C();
});
attempt("returns a primitive", () => {
  class C extends Base {
    constructor() {
      super();
      return 1;
    }
  }
  new C();
});
attempt("returns undefined", () => {
  class C extends Base {
    constructor() {
      super();
      return undefined;
    }
  }
  print(new C().b);
});
attempt("a base class may return a primitive", () => {
  class C {
    constructor() {
      this.v = 2;
      return 7;
    }
  }
  print(new C().v);
});
attempt("this in an arrow before super", () => {
  class C extends Base {
    constructor() {
      const f = () => this;
      f();
      super();
    }
  }
  new C();
});
attempt("super.method before super", () => {
  class P {
    m() {
      return 1;
    }
  }
  class C extends P {
    constructor() {
      super.m();
      super();
    }
  }
  new C();
});
attempt("extends a number", () => {
  const n = 5;
  class C extends n {}
  return C;
});
// (V8's message quotes the function's source, which the VM does not keep)
attempt("extends an arrow", () => {
  class C extends (() => 1) {}
  return C;
}, true);
attempt("extends a bad prototype", () => {
  function F() {}
  F.prototype = 3;
  class C extends F {}
  return C;
});
attempt("call without new", () => {
  class C {}
  C();
});
attempt("derived call without new", () => {
  class C extends Base {}
  C();
});
attempt("getter only", () => {
  class C {
    get v() {
      return 1;
    }
  }
  const c = new C();
  c.v = 2;
});
attempt("getter only on a literal", () => {
  const o = { get v() { return 1; } };
  o.v = 2;
});
attempt("throwing constructor", () => {
  class C {
    constructor() {
      throw new RangeError("from ctor");
    }
  }
  new C();
});
attempt("throwing field", () => {
  class C {
    x = (() => {
      throw new TypeError("from field");
    })();
  }
  new C();
});
attempt("throwing super", () => {
  class P {
    constructor() {
      throw new Error("from parent");
    }
  }
  class C extends P {
    constructor() {
      super();
    }
  }
  new C();
});
