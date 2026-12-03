// A private member wherever a member can be: a destructuring target (array, object, with
// defaults), a `for..of` / `for..in` head, an optional chain (`o?.#x`, `o?.#m()`, a chain that
// stops before it), a call's callee (`o.#m()` with `o` as `this`, `o.#f()` of a field holding a
// function, an accessor returning one), `new o.#C()`, `typeof`, a template, a spread argument.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

class Box {
  #v = 0;
  #w = 0;
  #log = [];
  #fn = function () {
    return this === undefined ? "no this" : "this is a " + typeof this;
  };
  #K = class {
    constructor(x) {
      this.x = x;
    }
  };
  get #getFn() {
    return (x) => "from getter " + x;
  }
  #m(...a) {
    this.#log.push(a.length);
    return this instanceof Box;
  }
  run() {
    [this.#v, this.#w = 5] = [1];
    const a = this.#v + "/" + this.#w;
    ({ v: this.#v, w: this.#w = 6 } = { v: 2 });
    const b = this.#v + "/" + this.#w;
    [, ...this.#log] = [0, "x", "y"];
    const c = this.#log.join("");
    for (this.#v of [3, 4]) {}
    const d = this.#v;
    for (this.#w in { k1: 1, k2: 2 }) {}
    const e = this.#w;
    return [a, b, c, d, e].join(",");
  }
  calls() {
    const args = [1, 2, 3];
    return [this.#m(), this.#m(...args), this.#fn(), this.#getFn(7), new this.#K(8).x, typeof this.#m, `${this.#v}`, this.#log.join("")].join(",");
  }
  static opt(o) {
    return String(o?.#v) + "," + String(o?.#m()) + "," + String(o?.inner?.#v);
  }
}

const b = new Box();
console.log("targets", b.run());
console.log("calls", b.calls());
console.log("optional", Box.opt(undefined), Box.opt(null), Box.opt(new Box()));
attempt("optional on a plain object", () => Box.opt({}));
attempt("optional chain into a plain object", () => Box.opt({ inner: {} }));
