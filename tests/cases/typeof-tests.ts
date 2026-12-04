// @jit: kinds, tally
// `typeof x` compared with a string literal is a test of the value's tag (`JTypeOf`): every kind of
// value against every string typeof gives, with ===, !==, == and !=, the literal on either side, as
// a condition and as a value; strings typeof never gives (always unequal, the operand still
// evaluated, its dead zone still an error); a name declared nowhere; callable and plain proxies,
// revoked ones; in typed code the JIT compiles (`kinds`, `tally`), and in untyped code.
const names = ["undefined", "object", "boolean", "number", "string", "symbol", "function"];
class C {}
const target = () => 1;
const { proxy: revokedFn, revoke: r1 } = Proxy.revocable(target, {});
const { proxy: revokedObj, revoke: r2 } = Proxy.revocable({}, {});
r1();
r2();
const values: any[] = [
  undefined, null, true, false, 0, -0, 1, -1, 2147483647, -2147483648, 1.5, NaN, Infinity, "", "s",
  Symbol("q"), Symbol.iterator, {}, [], [1, 2], new Uint8Array(2), Math, /r/, new Date(0),
  function () {}, () => 1, C, Math.sqrt, print, target.bind(null), new Proxy(target, {}), new Proxy({}, {}),
  new Proxy(C, {}), revokedFn, revokedObj, Object.create(null),
];

// Each comparison form, as a condition: a letter per name where the test holds.
function letters(x: any): string {
  let s = "";
  if (typeof x === "undefined") s += "u";
  if (typeof x === "object") s += "o";
  if (typeof x === "boolean") s += "b";
  if (typeof x === "number") s += "n";
  if (typeof x === "string") s += "s";
  if (typeof x === "symbol") s += "y";
  if (typeof x === "function") s += "f";
  if ("number" !== typeof x) s += "-";
  if ("object" == typeof x) s += "O";
  if (typeof x != "function") s += "~";
  if (!(typeof x === "string")) s += "!";
  return s;
}
print(values.map(letters).join(" "));

// As values: a boolean of each test, and in `&&` / `||` / `?:`.
function bools(x: any): string {
  const a = typeof x === "number";
  const b = typeof x !== "object";
  const c = "function" == typeof x;
  const d = typeof x != "undefined";
  const e = typeof x === "number" || typeof x === "string";
  const f = typeof x === "object" && x !== null;
  const g = typeof x === "symbol" ? "Y" : typeof x === "boolean" ? "B" : "_";
  return [a, b, c, d, e, f].map((v) => (v === true ? "T" : v === false ? "F" : "?")).join("") + g;
}
print(values.map(bools).join(" "));

// The same as `typeof x` made into a string: the two must agree for every value and name.
let agree = 0, total = 0;
for (const v of values) {
  for (const n of names) {
    total++;
    const t = typeof v;
    if ((t === n) === eq(v, n)) agree++;
  }
}
function eq(v: any, n: string): boolean {
  switch (n) {
    case "undefined": return typeof v === "undefined";
    case "object": return typeof v === "object";
    case "boolean": return typeof v === "boolean";
    case "number": return typeof v === "number";
    case "string": return typeof v === "string";
    case "symbol": return typeof v === "symbol";
    default: return typeof v === "function";
  }
}
print("agree", agree, "of", total);

// Strings typeof never gives: never equal, and the operand still runs.
let runs = 0;
const tick = (v: any) => { runs++; return v; };
print(typeof tick(1) === "bigint", typeof tick(1) !== "bigint", typeof tick("s") == "Number", typeof tick(null) != "", "num" === typeof tick(2), runs);
const unknown = typeof tick(0) === "bigint" ? "yes" : "no";
print(unknown, runs);
// A template literal is no string literal: compared as written, the same answer.
print(typeof 1 === `number`, typeof "a" !== `string`);
// A name in its dead zone is an error, whatever the string; one declared nowhere is "undefined".
try {
  print(typeof later === "bogus");
} catch (e) {
  print("dead zone:", (e as Error).name);
}
let later = 1;
print(typeof notDeclaredAnywhere === "undefined", typeof notDeclaredAnywhere !== "undefined", "undefined" == typeof alsoNotDeclared);
(globalThis as any).madeLater = () => 0;
print(typeof (globalThis as any).madeLater === "function", typeof madeLater === "function", later);
declare const madeLater: unknown;
declare const notDeclaredAnywhere: unknown;
declare const alsoNotDeclared: unknown;

// In typed code: the JIT compiles these (each a tenth typed at least) and tests the tags inline.
function kinds(xs: any[], n: i32): string {
  let num: i32 = 0, str: i32 = 0, obj: i32 = 0, fun: i32 = 0, und: i32 = 0, boo: i32 = 0, sym: i32 = 0;
  let sum: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const x = xs[i];
    if (typeof x === "number") { num = i32(num + 1); sum += f64(x); }
    if ("string" === typeof x) str = i32(str + 1);
    if (typeof x == "object") obj = i32(obj + 1);
    if (typeof x !== "function") {} else fun = i32(fun + 1);
    if (typeof x === "undefined") und = i32(und + 1);
    if (typeof x === "boolean") boo = i32(boo + 1);
    if (typeof x === "symbol") sym = i32(sym + 1);
  }
  return [num, str, obj, fun, und, boo, sym, sum].join(",");
}
print(kinds(values, i32(values.length)));
function tally(xs: any[]): f64 {
  let s: f64 = 0;
  for (let k: i32 = 0; k < 300; k++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      const x = xs[i];
      if (typeof x === "number") s += 1;
      else if (typeof x === "function") s += 2;
      else if (typeof x === "object") s += 3;
      else s += 0.5;
    }
  }
  return s;
}
print(tally(values));
// A typed value's typeof is "number": a double and an int32 register.
function typedValues(a: f64, b: i32): string {
  return [typeof a === "number", typeof b === "number", typeof (a * 2) === "string", typeof b !== "object"].join(",");
}
print(typedValues(1.5, 3));
