// ToInt32 / ToUint32 of exactly 2^63 (the double 9223372036854775808). 2^63 mod 2^32 is 0.
let p = 1;
for (let i = 0; i < 63; i++) p = p * 2;
print(p | 0, p & -1, p ^ 0, p >>> 0, ~p, i32(p));
// its neighbours, which take other paths
const below = p - 1024; // the double below 2^63
const above = p + 2048; // the double above 2^63
print(below | 0, above | 0, -p | 0, (-p - 2048) | 0, (p * 2) | 0);
print(9223372036854775808 | 0, 9223372036854775807 | 0, -9223372036854775808 | 0);
