// ++ / -- at the int32 limits, as values (prefix / postfix), on every kind of storage: a module
// slot, a function register, a captured cell, a property, an array element.
let m = 2147483647;
print(m++, m, ++m, m);
let mn = -2147483648;
print(mn--, mn, --mn, mn);
function regs() {
  let a = 2147483646;
  print(a++, a, a++, a, ++a, a);
  let b = -2147483647;
  print(b--, b, --b, b);
  let c = 2147483647;
  c++;
  c--;
  print(c, c === 2147483647);
}
regs();
function cells() {
  let c = 2147483647;
  const inc = () => c++;
  const dec = () => --c;
  print(inc(), c, inc(), c, dec(), dec(), c);
}
cells();
const o = { v: 2147483647, w: -2147483648 };
print(o.v++, o.v, ++o.v, o.w--, o.w, --o.w);
const arr = [2147483647, -2147483648];
print(arr[0]++, arr[0], ++arr[1], arr[1]--, --arr[1], arr[1]);
// loops whose counters cross the limits
let s = 0;
for (let i = 2147483640; i < 2147483650; i++) s = s + 1;
let last = 0;
for (let i = 2147483645; i <= 2147483649; i++) last = i;
print(s, last);
for (let i = -2147483646; i > -2147483651; i--) last = i;
print(last);
