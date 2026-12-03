// `==` and `!=` on primitives (the IsLooselyEqual table): numbers and strings convert, booleans
// become numbers, null and undefined equal each other only, NaN equals nothing, objects compare by
// identity with each other and are never equal to null / undefined; `x == null` as the nullish
// test; as a condition and as a value.
const vals = [undefined, null, true, false, 0, -0, 1, 2, 0 / 0, 1 / 0, "", "0", "1", "  1  ", "true", "abc", "1e0", "0x10", 16];
const names = vals.map((v) => (typeof v === "string" ? '"' + v + '"' : "" + v));
for (let i = 0; i < vals.length; i++) {
  let row = names[i] + ":";
  for (let j = 0; j < vals.length; j++) row += vals[i] == vals[j] ? "1" : ".";
  print(row);
}
let ne = "";
for (const v of vals) ne += v != 1 ? "1" : ".";
print("!= 1:", ne);
const o = { a: 1 };
const p = { a: 1 };
const arr = [1];
print(o == o, o == p, o != p, arr == arr, o == null, null == o, undefined == arr, o != undefined);
function isNil(x) {
  return x == null;
}
function notNil(x) {
  return x != undefined;
}
print(vals.map(isNil).map((x) => (x ? 1 : 0)).join(""), vals.map(notNil).map((x) => (x ? 1 : 0)).join(""));
let undefinedShadow = 0;
if (undefinedShadow == 0) print("zero == 0");
let count = 0;
for (let i = 0; i < 5; i++) if (i == "3" || i == true) count++;
print(count);
