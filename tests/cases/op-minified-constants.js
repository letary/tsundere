// A minifier's spellings of the constants (`!0`, `!1`, `void 0`, `!""`) are the constants: as
// values, as conditions, compared with `===` / `!==` / `==` / `!=` on either side, in array
// literals, as defaults. `void` of anything else still runs it; `undefined` shadowed is a name.
let calls = 0;
function t(v) {
  calls++;
  return v;
}
print(!0, !1, void 0, !"", !"a", !null, !!0, !!1, !void 0, void "x", !-0, !0.5);
print(typeof !0, typeof void 0, [!0, !1, void 0, !0], [void 0].length);
if (!0) print("if !0");
if (!1) print("never");
else print("else !1");
let n = 0;
while (!1) n++;
do n++;
while (!1);
for (; !0; ) {
  n++;
  break;
}
print(n, !0 ? "a" : "b", !1 ? "a" : "b", void 0 ? 1 : 2);
const values = [0, 1, "", "s", null, void 0, !0, !1, {}, NaN];
for (const v of values) {
  print(v === void 0, void 0 === v, v !== void 0, v === !0, !1 === v, v !== !1, v == void 0, void 0 != v, v === null);
}
function d(a = !1, b = void 0, c = !0) {
  return [a, b, c];
}
print(d(), d(1, 2, 3), d(void 0, null, !1));
print(void t(1), calls, void (calls += 10), calls);
function shadow(undefined) {
  return [undefined, void 0 === undefined, undefined === void 0];
}
print(shadow(5), shadow());
const o = { a: !0, b: !1, c: void 0 };
print(o.a, o.b, o.c, "c" in o);
let x = !1;
x = x === !1 ? !0 : x;
print(x, x === !0 && !1 !== x);
