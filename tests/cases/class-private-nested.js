// Private names are lexical: an inner class's `#x` shadows an outer one's inside it, an outer
// name is reached from an inner class that does not declare it, from nested functions and
// arrows, from object literal methods, field initialisers, static blocks and computed keys; the
// heritage of a class sees its enclosing class's names, not its own.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

class Outer {
  #x = "outer x";
  #y = "outer y";
  static #s = "outer static";
  make() {
    const outer = this;
    class Inner {
      #x = "inner x";
      readX(o) {
        return o.#x;
      }
      readY(o) {
        return o.#y;
      }
      static readS() {
        return Outer.#s;
      }
    }
    const i = new Inner();
    return [i.readX(i), i.readY(outer), Inner.readS()];
  }
  shadowed() {
    const i = this.make();
    return i.join(",");
  }
  innerReadsOuterX() {
    class Inner {
      #x = 1;
      static read(o) {
        return o.#x;
      }
    }
    return Inner.read(this);
  }
  closures() {
    const arrow = () => () => this.#x;
    const self = this;
    function plain() {
      return self.#y;
    }
    const obj = {
      method() {
        return self.#x + "/" + this.tag;
      },
      tag: "literal",
    };
    return [arrow()(), plain(), obj.method()].join(",");
  }
}

const o = new Outer();
console.log("shadowed", o.shadowed());
attempt("inner name on an outer object", () => o.innerReadsOuterX());
console.log("closures", o.closures());

// Field initialisers, static blocks and computed keys reach the names.
let fromBlock;
class Places {
  #p = 10;
  q = this.#p + 1;
  r = (() => this.#p + 2)();
  static #sp = 20;
  static {
    fromBlock = (x) => #p in x;
  }
  static [String(#sp in {})]() {
    return "computed key";
  }
  static t = this.#sp;
}
const pl = new Places();
console.log("places", pl.q, pl.r, fromBlock(pl), fromBlock({}), Places.t, typeof Places.false);

// The heritage is outside the class's own private scope.
class Left {}
class Right {}
class Host {
  #tag = "host";
  derive() {
    return class extends (this.#tag === "host" ? Left : Right) {
      #tag = "derived";
      tag() {
        return this.#tag;
      }
    };
  }
}
const D = new Host().derive();
console.log("heritage", new D().tag(), new D() instanceof Left);

// A class made in a loop: each one's instances are its own.
const classes = [];
for (let i = 0; i < 3; i++) {
  classes.push(
    class {
      #i = i;
      static read(x) {
        return x.#i;
      }
    },
  );
}
const insts = classes.map((K) => new K());
attempt("own instance", () => classes[1].read(insts[1]));
attempt("other loop class", () => classes[1].read(insts[2]));
