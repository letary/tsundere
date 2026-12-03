// Compound assignment and ++ / -- on properties and elements: every operator, as statements and
// as values, on nested receivers, with ints, doubles and at the int32 limit.
const o = { x: 10 };
o.x += 5;
o.x -= 3;
o.x *= 4;
print(o.x);
o.x /= 8;
print(o.x);
o.x %= 4;
print(o.x);
o.x = 7;
o.x <<= 3;
o.x >>= 1;
o.x |= 1;
o.x &= 0x1d;
o.x ^= 0xff;
print(o.x);
o.x = -16;
o.x >>>= 28;
print(o.x);
o.x = 1.5;
o.x++;
o.x *= 2;
print(o.x, o.x++, ++o.x, o.x--, --o.x, o.x);
o.x = 2147483647;
o.x++;
print(o.x, (o.x += 2147483647), (o.x -= 4294967294));
const n = { a: { b: { c: 1 } } };
n.a.b.c += 10;
n.a.b.c++;
++n.a.b.c;
print(n.a.b.c, n.a.b.c--, n.a.b.c);
const arr = [1, 2, 3];
arr[0] += 10;
arr[1] *= arr[2];
arr[2]--;
++arr[2];
for (let i = 0; i < arr.length; i++) arr[i] <<= 1;
print(arr[0], arr[1], arr[2], arr[0]++, arr[0], --arr[1], arr[1]);
const grid = [[1, 2], [3, 4]];
grid[1][0] *= 10;
grid[0][1]++;
print(grid[0][0], grid[0][1], grid[1][0], grid[1][1]);
// the receiver and the key are evaluated once
let evals = 0;
function get() {
  evals++;
  return o;
}
let idx = 0;
get().x = 1;
get().x += 2;
get().x++;
arr[idx++] += 100;
print(o.x, evals, arr[0], arr[1], idx);
