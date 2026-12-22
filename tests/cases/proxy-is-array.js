// IsArray sees through a proxy: a proxy of an array is an array to `Array.isArray`, JSON,
// `concat`, `flat`, `Object.prototype.toString` and the species of a new array; a revoked one is
// a TypeError there.
const list = [1, [2, [3]], "x"];
const p = new Proxy(list, {});
const pp = new Proxy(p, {});
const notArray = new Proxy({ length: 1, 0: "a" }, {});
const show = (f) => {
  try {
    print(f());
  } catch (e) {
    print(e.name + ": " + e.message);
  }
};
print(Array.isArray(p), Array.isArray(pp), Array.isArray(notArray), Array.isArray(new Proxy(function () {}, {})));
print(Object.prototype.toString.call(p), Object.prototype.toString.call(pp), Object.prototype.toString.call(notArray));

// JSON.
print(JSON.stringify(p), JSON.stringify(pp), JSON.stringify(notArray));
print(JSON.stringify({ a: p, b: [p, notArray] }), JSON.stringify([p], null, 1));
print(JSON.stringify({ a: 1, b: 2, c: 3 }, new Proxy(["c", "a"], {})));
print(JSON.stringify(new Proxy([], {})), JSON.stringify(new Proxy([undefined, () => 1], {})));
const seen = [];
const logged = new Proxy(["a", "b"], { get: (t, k, r) => (seen.push(String(k)), Reflect.get(t, k, r)) });
print(JSON.stringify(logged), seen.join());
const doubled = new Proxy([1, 2, 3], { get: (t, k) => (typeof k === "string" && /^\d+$/.test(k) ? t[k] * 2 : t[k]) });
print(JSON.stringify(doubled), JSON.stringify({ doubled }, (k, v) => v));
print(JSON.stringify(JSON.parse("[1,[2,{\"a\":[3]}]]", function (k, v) { return Array.isArray(v) ? new Proxy(v, {}) : v; })));
print(JSON.stringify(JSON.parse("[1,2,3]", function (k, v) { return Array.isArray(this) && !Array.isArray(v) ? v * 10 : v; })));
const selfRef = [];
selfRef.push(new Proxy(selfRef, {}));
show(() => JSON.stringify(selfRef).length);

// concat, flat, flatMap.
print(JSON.stringify([0].concat(p)), [0].concat(p, pp).length, [0].concat(notArray).length);
print(JSON.stringify(p.concat([9])), JSON.stringify(Array.prototype.concat.call(p, p)));
print(JSON.stringify([p, [p]].flat()), JSON.stringify([pp].flat(Infinity)), JSON.stringify([notArray].flat().length));
print(JSON.stringify([1, 2].flatMap((x) => new Proxy([x, x * 2], {}))));
const spread = new Proxy([1, 2], {});
const unspread = [1, 2];
unspread[Symbol.isConcatSpreadable] = false;
print([0].concat(spread).length, [0].concat(unspread).length, [0].concat(new Proxy(unspread, {})).length);

// The species of a new array: a proxy of an array asks its `constructor`.
class Stack extends Array {}
const ps = new Proxy(Stack.from([1, 2, 3]), {});
print(ps.map((x) => x * 2) instanceof Stack, ps.filter(() => true) instanceof Stack, ps.slice(1) instanceof Stack);
print(p.map((x) => typeof x).join(), Array.isArray(p.map((x) => x)), p.slice(0, 1).length, p.filter(() => true).length);
print(Array.prototype.map.call(notArray, (x) => x + "!").join(), Array.isArray(Array.prototype.map.call(notArray, (x) => x)));

// A revoked proxy.
const { proxy: gone, revoke } = Proxy.revocable([1], {});
revoke();
show(() => Array.isArray(gone));
show(() => JSON.stringify([gone]));
show(() => [].concat(gone));
show(() => [gone].flat());
show(() => Object.prototype.toString.call(gone));
show(() => JSON.stringify({}, gone));

// What stays the target's own affair.
print(p.length, p[1][0], [...p].length, Array.from(p).length, p instanceof Array, p.join("-"));
print(Array.isArray(Object.create(p)), Array.isArray({ __proto__: [] }));
