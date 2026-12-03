// === compares numbers by value whatever their representation (int32 or double), everything
// else by identity. Checked as values and as conditions, with registers and constants.
const i = 3;
const d = 6 / 2; // the double 3
print(i === d, d === 3, 3 === d, i !== d, d !== 3, d === 3.0, d === i * 1);
const half = 0.5;
print(half + half === 1, half + half === i - 2, half * 4 === 2, 0.1 + 0.2 === 0.3);
print(0 === -0, 0 / 1 === -0 / 1, -0 === 0);
print(2147483647 + 1 === 2147483648, -2147483648 - 1 === -2147483649, 4294967296 === 65536 * 65536);
print(null === undefined, undefined === undefined, null === null, true === true, true === false);
print(1 === true, 0 === false, 0 === null, 0 === undefined, false === null);
const o = {};
const p = {};
const q = o;
print(o === o, o === p, o === q, o !== p, q !== o);
const f = () => 1;
const g = () => 1;
print(f === f, f === g);
const a = [];
const b = a;
print(a === b, a === [], a.push === b.push);
let hits = 0;
if (d === 3) hits += 1;
if (3 === d) hits += 2;
if (i === d) hits += 4;
if (d !== i) hits += 8;
if (o === q) hits += 16;
if (o !== p) hits += 32;
if (undefined === null) hits += 64;
print(hits);
let eq = d === i;
print(eq, eq === true);
let missing;
print(missing === undefined, missing !== undefined, missing === null);
