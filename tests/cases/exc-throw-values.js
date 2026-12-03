// Every kind of value can be thrown and arrives in the catch binding unchanged: int32 and double
// numbers (-0, NaN, Infinity), strings, booleans, null, undefined, objects, arrays, functions,
// errors; thrown from an expression and from a nested function; a catch without a binding.
function thrown(v) {
  try {
    throw v;
  } catch (e) {
    return e;
  }
}
print(thrown(7), thrown(-3), thrown(2.5), 1 / thrown(-0), thrown(0 / 0), thrown(1 / 0), thrown(2147483647 + 1));
print(thrown("") === "", thrown("text"), thrown(true), thrown(false), thrown(null), thrown(undefined));
const o = { k: 1 };
const a = [1, 2];
const f = function () {
  return 9;
};
const err = new Error("e");
print(thrown(o) === o, thrown(o).k, thrown(a) === a, thrown(a).length, thrown(f) === f, thrown(f)(), thrown(err) === err);
print(typeof thrown(1), typeof thrown("s"), typeof thrown(null), typeof thrown(undefined), typeof thrown(f), typeof thrown(o));
let n = 0;
try {
  n = 1;
  throw n + 41;
} catch (e) {
  print(e, n);
}
try {
  (() => {
    throw "from an arrow";
  })();
} catch (e) {
  print(e);
}
try {
  throw 1;
} catch {
  print("no binding");
}
// nothing thrown: the catch clause does not run
try {
  n = 2;
} catch (e) {
  n = -1;
}
print(n);
// a thrown value is the same value: an object keeps its identity and its properties
const box = { items: [1, 2, 3] };
try {
  throw box;
} catch (e) {
  e.items.push(4);
}
print(box.items.length);
