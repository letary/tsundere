// The value of a postfix `++` / `--` is the old value converted with ToNumber (`"5"++` is 5, a
// number), wherever the variable lives: a module slot, a register, a cell, an upvalue, a member.
let s = "5";
const t = s++;
print(typeof t, t + 1, typeof s, s);
function regs() {
  let a = "7";
  const b = a--;
  let c = "3";
  c = c++;
  let d = "1.5";
  const e = d++ + 1;
  let n = null;
  const m = n++;
  let u;
  const v = u--;
  print(typeof b, b + 1, a, typeof c, c + 1, e, d, m, n, v, u);
}
regs();
function cells() {
  let a = "10";
  const get = () => a;
  const b = a++;
  const inner = () => {
    const old = a--;
    return typeof old + " " + (old + 1);
  };
  print(typeof b, b + 1, get(), inner(), get());
}
cells();
const o = { v: "7", w: true };
const u = o.v++;
const w = o.w--;
print(typeof u, u + 1, o.v, typeof w, w, o.w);
const arr = ["2"];
const x = arr[0]++;
print(typeof x, x + 1, arr[0]);
let p = "4";
print(++p + 1, typeof p);
