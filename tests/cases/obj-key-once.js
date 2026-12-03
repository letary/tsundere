// @engine: V8 converts the key of `a[k] op= v`, `a[k]++` and `a[k] ??= v` twice, for the read and for the write; the spec (and test262) once: the conversion counts are this engine's
// A computed key is converted once, where the spec converts it: `a[k] op= v`, `a[k]++` and the
// logical assignments read and write through one reference, which keeps the key its read
// converted; a destructuring source key converts before the target is evaluated, a target's key
// when the value is stored.
const log = [];
const key = (name) => ({
  toString() {
    log.push("toString " + name);
    return name;
  },
});
const o = { a: 1, b: 2, c: null, d: 0, e: 10 };
o[key("a")] += 5;
o[key("b")]++;
++o[key("b")];
o[key("c")] ??= "set";
o[key("d")] ||= "or";
o[key("e")] &&= "and";
o[key("e")] **= 1;
print(JSON.stringify(o));
print(log.join(", "));

// On an array: an index key, a key object that converts to an index, a fresh index.
const arr = [1, 2, 3];
arr[1] += 10;
arr[key("2")] *= 3;
arr[key("3")] ??= 4;
let i = 0;
arr[i++] += 100;
print(arr.join(), i, log.length);

// A key that converts to a symbol.
const sym = Symbol("s");
const counted = { n: 0, [sym]: 1 };
const toSym = {
  [Symbol.toPrimitive]() {
    counted.n++;
    return sym;
  },
};
counted[toSym] += 1;
counted[toSym]++;
print(counted[sym], counted.n);

// The base is checked before the key converts: nothing converts on undefined.
log.length = 0;
let nothing;
try {
  nothing[key("x")] += 1;
} catch (e) {
  print(e.constructor.name, log.length);
}

// A getter and a setter see one key, in order.
const accessed = [];
const target = {
  get p() {
    accessed.push("get");
    return 1;
  },
  set p(v) {
    accessed.push("set " + v);
  },
};
log.length = 0;
target[key("p")] += 1;
print(accessed.join(", "), log.join(", "));

// Destructuring: the source key, then the target and its key, the read, the target key's
// conversion, the write.
const order = [];
const tracked = (what, name) => ({
  toString() {
    order.push(what + " converted");
    return name;
  },
});
const sink = {
  set q(v) {
    order.push("set " + v);
  },
};
({ [(order.push("source key"), tracked("source key", "p"))]: (order.push("target"), sink)[(order.push("target key"), tracked("target key", "q"))] } = {
  get p() {
    order.push("get");
    return 7;
  },
});
print(order.join(", "));

// A rest after a computed key leaves out the converted key.
const { [key("a")]: first, ...rest } = { a: 1, b: 2, c: 3 };
print(first, JSON.stringify(rest));

// The names assignments give: a logical assignment names an anonymous function, a
// parenthesised target does not.
let f;
f ||= function () {};
let g = 1;
g &&= () => {};
let h;
(h) = function () {};
let k2 = null;
k2 ??= class {};
print(JSON.stringify([f.name, g.name, h.name, k2.name]));
let x;
(x) = 5;
(x) += 1;
(o.a) = "paren member";
print(x, o.a);
