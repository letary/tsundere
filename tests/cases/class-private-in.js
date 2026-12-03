// `#x in o`: an own-name test that never throws for an object (its prototypes do not count, a
// proxy's traps are not asked) and is a TypeError for a primitive; for a method or an accessor
// it tests the class's brand.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

class Brand {
  #field;
  #method() {}
  get #getter() {
    return 1;
  }
  static #sfield;
  static #smethod() {}
  static test(o) {
    return [#field in o, #method in o, #getter in o, #sfield in o, #smethod in o].join(",");
  }
  static isBrand(o) {
    return #field in o ? "yes" : "no";
  }
}

console.log("instance", Brand.test(new Brand()));
console.log("class", Brand.test(Brand));
console.log("plain", Brand.test({}));
console.log("inheritor", Brand.test(Object.create(new Brand())));
console.log("prototype", Brand.test(Brand.prototype));
let asked = 0;
const proxy = new Proxy(new Brand(), {
  has() {
    asked++;
    return true;
  },
});
console.log("proxy of an instance", Brand.test(proxy), asked);
console.log("condition", Brand.isBrand(new Brand()), Brand.isBrand([]));
attempt("number", () => Brand.test(1));
attempt("string", () => Brand.test("#field"));
attempt("undefined", () => Brand.test(undefined));
attempt("null", () => Brand.test(null));
attempt("symbol", () => Brand.test(Symbol("s")));
attempt("function", () => Brand.test(function () {}));

// The right operand is evaluated once, after the name is resolved.
class Order {
  #x;
  static run() {
    let n = 0;
    const r = #x in (n++, new Order());
    return r + ":" + n;
  }
}
console.log("order", Order.run());
