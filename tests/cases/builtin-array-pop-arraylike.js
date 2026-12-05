// `Array.prototype.pop` on an object that is no array: its last index read, deleted, and `length`
// set one less, through any getter and setter on the way; an empty one gets `length` 0.
const o = { length: 3, 0: "a", 1: "b", 2: "c" };
print(Array.prototype.pop.call(o), o.length, 2 in o, Object.keys(o).join());
const e = {};
print(Array.prototype.pop.call(e), e.length, Object.keys(e).join());
const s = { length: "2", 1: "x" };
print(Array.prototype.pop.call(s), s.length, typeof s.length);
const log = [];
const p = new Proxy({ length: 2, 0: 1, 1: 2 }, {
  get(t, k) {
    log.push("get " + String(k));
    return t[k];
  },
  set(t, k, v) {
    log.push("set " + String(k) + "=" + v);
    t[k] = v;
    return true;
  },
  deleteProperty(t, k) {
    log.push("delete " + String(k));
    return delete t[k];
  },
});
print(Array.prototype.pop.call(p), log.join(", "));
const f = Object.freeze({ length: 1, 0: "z" });
try {
  Array.prototype.pop.call(f);
} catch (err) {
  print(err.name);
}
print(Array.prototype.pop.call(5), typeof Array.prototype.pop.call(true));
try {
  Array.prototype.pop.call("ab");
} catch (err) {
  print(err.name);
}
