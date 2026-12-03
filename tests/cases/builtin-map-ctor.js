// The Map and Set constructors: `new` required, the adder read from the new object (which a
// subclass overrides), an iterable whose steps throw or give no entry (closed when the
// constructor's own step throws, not when `next` does), and the receiver checks.
class Counting extends Map {
  constructor(entries) {
    super(entries);
    this.extra = "field";
  }
  set(k, v) {
    print("set", k, v);
    return super.set(k, v * 10);
  }
}
const c = new Counting([["a", 1], ["b", 2]]);
print(c.get("a"), c.get("b"), c.size, c.extra, c instanceof Counting, c instanceof Map, Object.keys(c).join());
print(Object.prototype.toString.call(c), [...c.keys()].join(), Object.getPrototypeOf(Counting) === Map);

class Tagged extends Set {
  add(v) {
    return super.add("<" + v + ">");
  }
  has(v) {
    return super.has("<" + v + ">");
  }
}
const t = new Tagged(["x", "y", "x"]);
print(t.size, [...t].join(), t.has("x"), t instanceof Set);

class Plain extends Map {}
const p = new Plain([[1, 2]]);
print(p.get(1), p.size, p instanceof Plain, Object.getPrototypeOf(p) === Plain.prototype);

const attempt = (f) => {
  try {
    const r = f();
    print("ok", r === undefined ? "undefined" : typeof r);
  } catch (e) {
    print(e.constructor.name + ":", e.message);
  }
};
attempt(() => Map());
attempt(() => Set([1]));
attempt(() => new Map(5));
attempt(() => new Map({}));
attempt(() => new Set(true));
attempt(() => new Map([1]));
attempt(() => new Map(["ab"]));
attempt(() => new Map([[1, 2], null]));
attempt(() => Map.prototype.get.call({}, 1));
attempt(() => Map.prototype.set.call(1, 1, 1));
attempt(() => Map.prototype.has.call(undefined, 1));
attempt(() => Map.prototype.forEach.call([], () => {}));
attempt(() => Set.prototype.add.call({ size: 0 }, 1));
attempt(() => Set.prototype.add.call(new Map(), 1));
attempt(() => Map.prototype.get.call(new (class Box {})(), 1));
attempt(() => Set.prototype.values.call({}));
attempt(() => Map.prototype.entries.call(null));

// An iterable that logs its protocol, and fails where it is asked to.
function logged(items, fail) {
  return {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          if (fail === "next" && i === 1) throw new Error("next threw");
          return i < items.length ? { value: items[i++], done: false } : { value: undefined, done: true };
        },
        return() {
          print("  return called");
          return {};
        },
      };
    },
  };
}
attempt(() => new Map(logged([["a", 1], ["b", 2]])).size);
attempt(() => new Map(logged([["a", 1], "bad"])));
attempt(() => new Map(logged([["a", 1], ["b", 2]], "next")));
attempt(() => new Set(logged([1, 2, 3], "next")));
const getterEntry = {
  get 0() {
    throw new Error("key getter threw");
  },
};
attempt(() => new Map(logged([getterEntry])));
class Throwing extends Map {
  set(k) {
    if (k === "b") throw new Error("set threw at " + k);
    return super.set(k, 0);
  }
}
attempt(() => new Throwing(logged([["a"], ["b"], ["c"]])));

// The adder is read before the iterable is touched, and must be callable.
const saved = Map.prototype.set;
Map.prototype.set = 5;
attempt(() => new Map(logged([["a", 1]])));
attempt(() => new Map().size);
Map.prototype.set = saved;
const savedAdd = Set.prototype.add;
Set.prototype.add = function (v) {
  print("patched add", v);
  return savedAdd.call(this, v);
};
attempt(() => new Set([7, 8]).size);
Set.prototype.add = savedAdd;
attempt(() => new Set([7, 8]).size);
