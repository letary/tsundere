// The value properties of the global object: NaN and Infinity, numbers like any other, which a
// local binding may shadow (assigning the globals is a compile error: builtin-global-readonly).
print(NaN, Infinity, -Infinity, typeof NaN, typeof Infinity, NaN === NaN, NaN !== NaN, Infinity === 1 / 0);
print(Infinity > 1e308, -Infinity < -1e308, Infinity - Infinity, Infinity * 0, 1 / Infinity, 1 / -Infinity);
print(Infinity + 1 === Infinity, NaN + 1, Math.max(NaN, 1), Math.min(Infinity, 5), [NaN, Infinity].join());
print(`${NaN}|${Infinity}`, NaN + "", Infinity + "", -Infinity + "x");
function f() {
  const NaN = 5;
  let Infinity = "inf";
  Infinity = Infinity + "!";
  return NaN + " " + Infinity;
}
print(f(), NaN, Infinity);
const values = [NaN, Infinity, -Infinity, 0, -0];
let s = "";
for (let i = 0; i < values.length; i++) s += (values[i] === values[i]) + " ";
print(s);
