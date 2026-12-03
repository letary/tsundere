// Closed arrays: frozen, sealed, not extensible.
"use strict";
function attempt(f) {
  try {
    const r = f();
    return r === undefined ? "ok" : "ok " + JSON.stringify(r);
  } catch (e) {
    return e.constructor.name + ": " + e.message;
  }
}
function report(name, a) {
  console.log(name, JSON.stringify(a), a.length, Object.isFrozen(a), Object.isSealed(a), Object.isExtensible(a));
}
const frozen = Object.freeze([1, 2, 3]);
report("frozen", frozen);
console.log(attempt(() => { frozen[0] = 9; }));
console.log(attempt(() => { frozen[3] = 9; }));
console.log(attempt(() => frozen.push(4)));
console.log(attempt(() => frozen.pop()));
console.log(attempt(() => { frozen.length = 0; }));
console.log(attempt(() => { delete frozen[1]; }));
console.log(attempt(() => frozen.sort()));
console.log(attempt(() => frozen.reverse()));
console.log(attempt(() => frozen.splice(0, 1)));
console.log(attempt(() => frozen.fill(0)));
console.log(attempt(() => frozen.shift()));
console.log(attempt(() => frozen.unshift(0)));
console.log(attempt(() => { frozen.name = "x"; }));
report("frozen still", frozen);
// Reading is as ever.
let sum = 0;
for (const v of frozen) sum += v;
for (let i = 0; i < frozen.length; i++) sum += frozen[i];
console.log(sum, frozen.map((x) => x * 2).join(), frozen.slice(1).join(), frozen.includes(2), [...frozen, 4].length, frozen.concat([5]).length);
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(frozen, 0)), JSON.stringify(Object.getOwnPropertyDescriptor(frozen, "length")));
// A copy is an ordinary array.
const copy = frozen.slice();
copy.push(4);
copy[0] = 0;
report("copy", copy);

const sealed = Object.seal([1, 2, 3]);
report("sealed", sealed);
console.log(attempt(() => { sealed[0] = 9; }));
console.log(attempt(() => { sealed[3] = 9; }));
console.log(attempt(() => sealed.push(4)));
console.log(attempt(() => sealed.pop()));
console.log(attempt(() => { delete sealed[1]; }));
console.log(attempt(() => { sealed.length = 1; }));
console.log(attempt(() => sealed.reverse()));
console.log(attempt(() => sealed.sort((a, b) => a - b)));
console.log(attempt(() => sealed.fill(7)));
report("sealed still", sealed);
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(sealed, 0)));

const closed = Object.preventExtensions([1, 2, 3]);
report("not extensible", closed);
console.log(attempt(() => { closed[0] = 9; }));
console.log(attempt(() => { closed[3] = 9; }));
console.log(attempt(() => closed.push(4)));
console.log(attempt(() => closed.pop()));
console.log(attempt(() => { closed[2] = 3; }));
console.log(attempt(() => { delete closed[0]; }));
console.log(attempt(() => { closed[0] = 1; }));
console.log(attempt(() => { closed.length = 1; }));
report("not extensible still", closed);
// Empty arrays, nested constants, a frozen array as a prototype's value and in a frozen object.
report("empty frozen", Object.freeze([]));
report("empty closed", Object.preventExtensions([]));
const table = Object.freeze({ rows: Object.freeze([Object.freeze([1, 2]), Object.freeze([3, 4])]) });
console.log(table.rows[1][0], attempt(() => { table.rows[1][0] = 0; }), attempt(() => table.rows.push(1)), Object.isFrozen(table.rows[0]));
console.log(attempt(() => Object.defineProperty(frozen, 0, { value: 1 })), attempt(() => Object.defineProperty(frozen, 0, { value: 2 })), attempt(() => Object.defineProperty(frozen, 5, { value: 2 })));
console.log(Array.isArray(frozen), Object.keys(frozen).join(), Object.entries(sealed).length);
