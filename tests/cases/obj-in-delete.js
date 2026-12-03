// `in` (HasProperty: own or inherited, accessors too) and `delete` (own properties; strict mode
// raises for what cannot be deleted).
class P {
  m() {}
  get g() {
    return 1;
  }
}
const o = new P();
o.own = undefined;
print("own" in o, "m" in o, "g" in o, "nope" in o, "constructor" in o);
const arr = [1, 2];
print(0 in arr, 2 in arr, "1" in arr, "length" in arr, "push" in arr);
function f() {}
print("name" in f, "length" in f, "prototype" in f, "call" in f, "prototype" in (() => 1));
// keys convert through ToPrimitive
const key = { toString() { return "own"; } };
print(key in o, 1 in { 1: "x" }, 1.5 in { "1.5": 0 });
// the right side must be an object
try {
  print("a" in "abc");
} catch (e) {
  print(e.name, e.message);
}

// delete: the property is gone, the others keep their values
const d = { a: 1, b: 2, c: 3, d: 4 };
print(delete d.b, d.b, "b" in d, d.a, d.c, d.d);
d.b = "again";
print(d.b, d.c, delete d["a"], "a" in d, delete d.nothing, delete d[1]);
// an inherited property is not the object's: deleting does nothing
print(delete o.m, typeof o.m, delete o.own, "own" in o);
// deleting from an object past its inline slots, and from a function
const big = {};
for (let i = 0; i < 12; i++) big["k" + i] = i;
delete big.k3;
delete big.k10;
let s = 0;
for (let i = 0; i < 12; i++) s += big["k" + i] === undefined ? 100 : big["k" + i];
print(s, "k3" in big, big.k11);
f.extra = 1;
print(delete f.extra, "extra" in f, delete f.missing);
// a site that read a deleted property sees it gone
function readA(x) {
  return x.a;
}
const ic = { a: "here", b: 1 };
print(readA(ic), readA(ic));
delete ic.a;
print(readA(ic), ic.b);

// what cannot be deleted
const tries = [() => delete "abc"[0], () => delete "abc".length, () => delete f.prototype, () => delete P.prototype];
for (let i = 0; i < tries.length; i++) {
  try {
    print(tries[i]());
  } catch (e) {
    print(e.name);
  }
}
print(delete "abc".nothing, delete (5).x, delete o.m);
// delete of anything that is not a property is true
let x = 1;
print(delete (x + 1), x);
