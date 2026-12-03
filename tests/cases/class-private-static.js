// Static private members: fields, methods and accessors on the class itself, reached through the
// class or `this` in a static method; a subclass is another object and has none of them; static
// blocks see them; the class's brand is on it before its static fields run.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

class Registry {
  static #items = [];
  static #made = Registry.#count();
  static #count() {
    return Registry.#items.length;
  }
  static get #size() {
    return this.#items.length;
  }
  static set #size(n) {
    this.#items.length = n;
  }
  static seen = [];
  static {
    Registry.seen.push("block", Registry.#made, typeof Registry.#count);
    this.#items.push("from block");
  }
  static add(x) {
    this.#items.push(x);
    return this.#size;
  }
  static truncate(n) {
    this.#size = n;
    return Registry.#count();
  }
  static readItems(o) {
    return o.#items.length;
  }
  static callCount(o) {
    return o.#count();
  }
  static readSize(o) {
    return o.#size;
  }
}

console.log("seen", Registry.seen.join(","));
console.log("add", Registry.add("a"), Registry.add("b"));
console.log("truncate", Registry.truncate(1));
class Sub extends Registry {}
attempt("field through a subclass", () => Registry.readItems(Sub));
attempt("method through a subclass", () => Registry.callCount(Sub));
attempt("accessor through a subclass", () => Registry.readSize(Sub));
attempt("inherited static method, this = subclass", () => Sub.add("c"));
attempt("instance", () => Registry.callCount(new Registry()));
attempt("own", () => Registry.callCount(Registry));
console.log("names hidden", Object.getOwnPropertyNames(Registry).join(","));

// Static and instance names live side by side.
class Both {
  static #s = "static";
  #i = "instance";
  static read(o) {
    return [#s in o, #i in o].join(",");
  }
}
console.log("both", Both.read(Both), Both.read(new Both()));
