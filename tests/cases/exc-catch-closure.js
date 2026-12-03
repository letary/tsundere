// A catch binding captured by a closure: each catch gets its own binding; a closure keeps it
// after the clause, also when the binding is assigned; the binding shadows an outer name only in
// the clause.
const fs = [];
for (let i = 0; i < 3; i++) {
  try {
    throw "v" + i;
  } catch (e) {
    fs.push(() => e);
  }
}
print(fs[0](), fs[1](), fs[2]());
function make() {
  try {
    throw { n: 1 };
  } catch (err) {
    const get = () => err.n;
    const set = (v) => {
      err = { n: v };
    };
    set(5);
    return [get, err];
  }
}
const r = make();
print(r[0](), r[1].n);
function outer() {
  let saved;
  try {
    null.x;
  } catch (problem) {
    saved = function () {
      return problem.name;
    };
  }
  return saved();
}
print(outer());
const e = "outer";
let inner;
try {
  throw "inner";
} catch (e) {
  inner = () => e;
}
print(e, inner());
// captured and not captured in different iterations, with a finally
const kept = [];
for (let i = 0; i < 3; i++) {
  try {
    throw { i: i };
  } catch (x) {
    if (i !== 1) kept.push(() => x.i);
  } finally {
    kept.push(() => -i);
  }
}
let s = "";
for (let j = 0; j < kept.length; j++) s += kept[j]() + " ";
print(s);
