// Private fields are no properties: no listing shows them (keys, names, symbols, `Reflect`,
// `for..in`, JSON, spread, `Object.assign`, descriptors), closing an object leaves them
// writable and does not count them (`isFrozen` stays true), and a closed object still gets
// them; a proxy keeps its own, which no trap sees.
function attempt(label, f) {
  try {
    console.log(label, String(f()));
  } catch (e) {
    console.log(label, e.name, e.message);
  }
}

class Secret {
  #hidden = "h";
  static #count = 0;
  visible = "v";
  #m() {}
  get hidden() {
    return this.#hidden;
  }
  set(v) {
    this.#hidden = v;
    return this.#hidden;
  }
}

const s = new Secret();
const forIn = [];
for (const k in s) forIn.push(k);
console.log("keys", Object.keys(s).join(","), Object.getOwnPropertyNames(s).join(","));
console.log("symbols", Object.getOwnPropertySymbols(s).length, Reflect.ownKeys(s).length, Reflect.ownKeys(Secret).join(","));
console.log("for-in", forIn.join(","));
console.log("json", JSON.stringify(s), JSON.stringify({ s }));
console.log("spread", JSON.stringify({ ...s }), Object.keys(Object.assign({}, s)).join(","));
console.log("descriptors", Object.keys(Object.getOwnPropertyDescriptors(s)).join(","));
console.log("entries", Object.entries(s).length, Object.values(s).join(","));
const copy = { ...s };
attempt("a copy has no private field", () => Secret.prototype.set.call(copy, 1));

// Closing.
const frozen = new Secret();
Object.freeze(frozen);
attempt("write to a frozen object's field", () => frozen.set("still writable"));
console.log("frozen", Object.isFrozen(frozen), Object.isSealed(frozen), Object.isExtensible(frozen), frozen.hidden);
attempt("public write to frozen", () => {
  "use strict";
  frozen.visible = 1;
});

class Returns {
  constructor(o) {
    return o;
  }
}
class Stamp extends Returns {
  #tag = 1;
  static read(o) {
    return o.#tag;
  }
  static write(o, v) {
    o.#tag = v;
    return o.#tag;
  }
}
for (const [name, close] of [
  ["preventExtensions", Object.preventExtensions],
  ["seal", Object.seal],
  ["freeze", Object.freeze],
]) {
  const o = close({ a: 1 });
  new Stamp(o);
  console.log(name, Stamp.read(o), Stamp.write(o, 2), Object.isExtensible(o), Object.isSealed(o), Object.isFrozen(o), Object.keys(o).join());
}

// A proxy's own private fields; its traps are never asked for them.
const asked = [];
const handler = {};
for (const trap of ["get", "set", "has", "defineProperty", "getOwnPropertyDescriptor", "ownKeys", "deleteProperty"]) {
  handler[trap] = (...args) => {
    asked.push(trap);
    return Reflect[trap](...args);
  };
}
const target = {};
const proxy = new Proxy(target, handler);
new Stamp(proxy);
console.log("proxy", Stamp.read(proxy), Stamp.write(proxy, 7), asked.length);
attempt("the target has none", () => Stamp.read(target));
console.log("proxy keys", Object.keys(proxy).length);
