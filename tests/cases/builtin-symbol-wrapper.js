// Object(symbol) is a Symbol wrapper: an object whose valueOf, toString and description are its
// symbol's, which converts through Symbol.prototype[Symbol.toPrimitive].
const s = Symbol("d");
const w = Object(s);
print(typeof w, w instanceof Symbol, w.valueOf() === s, w.description, w.toString());
print(Object.prototype.toString.call(w), Object(s) === Object(s), Object(w) === w);
print(Symbol.prototype.valueOf.call(w) === s, Symbol.prototype.toString.call(w));
try {
  `${w}`;
} catch (e) {
  print("template:", e.constructor.name);
}
try {
  w + "";
} catch (e) {
  print("plus:", e.constructor.name);
}
const k = {};
k[w] = "keyed by the wrapper";
print(k[s]);
print(Object.assign(s, { extra: 1 }).extra, typeof Object.assign(s, {}));
try {
  Symbol.prototype.valueOf.call({});
} catch (e) {
  print(e.constructor.name);
}
