// Bitwise operators work on ToInt32 of their operands (ToUint32 for >>>), so doubles and values
// past 2^32 wrap; a shift count is taken mod 32.
const two32 = 4294967296;
print(two32 | 0, (two32 + 5) | 0, (two32 - 1) | 0, -two32 | 0, (two32 * 2 + 7) | 0, (two32 * 1024 + 3) | 0);
print(2147483648 | 0, 3000000000 | 0, -2147483649 | 0, 1.9 | 0, -1.9 | 0, 2147483647.5 | 0, -0.5 | 0);
print(1e10 | 0, 1e15 | 0, -1e15 | 0, 1e18 | 0, 1e19 | 0, -1e19 | 0, 1e20 | 0, 1e21 | 0, 1e300 | 0);
const inf = 1 / 0;
print(inf | 0, -inf | 0, (0 / 0) | 0, inf & 1, ~inf, (0 / 0) >>> 0);
// >>> yields an unsigned value, which can pass 2^31
print(-1 >>> 0, -1 >>> 1, -1 >>> 31, -1 >>> 28, -2147483648 >>> 0, 4294967295 >>> 0, two32 >>> 0, -two32 >>> 0);
print(1.5 >>> 0, -1.5 >>> 0, 3e9 >>> 1, 2147483648 >>> 0 === 2147483648);
// shift counts: mod 32, negative, doubles, past 2^32
print(1 << 31, 1 << 32, 1 << 33, 1 << -1, 3 << 30, -1 << 31, 1 << 1.5, 1 << two32, 1 << (two32 + 2));
print(-1 >> 40, 256 >> 36, -256 >> 4, -1 >> 31, -2147483648 >> 31, 2147483647 >> 30, -5 >> 1);
print(-1 >>> 32, 1 >>> 32, 256 >>> 36, -256 >>> 4, -256 >>> 36);
// ~, &, |, ^ with negatives and doubles
print(~0, ~-1, ~2147483647, ~-2147483648, ~4294967295, ~1.5, ~~3.7, ~~-3.7, ~~2147483648);
print(-1 & 255, 0x80000000 & 0x80000000, 0xffffffff ^ 0, 5 ^ -1, 0x7fffffff | 0x80000000, 6 & 3.9, 0xff00ff00 | 0);
// on variables (no constants involved) and compound assignment
let a = 0x12345678;
let b = -0x0f0f0f0f;
print(a & b, a | b, a ^ b, a << 4, a >> 4, a >>> 4, b >> 3, b >>> 3);
let x = 1;
x <<= 30;
x <<= 1;
print(x);
x >>= 1;
print(x);
x >>>= 1;
print(x);
x |= 0x100;
x &= ~0xf0;
x ^= 0xff;
print(x);
let u = -1;
u >>>= 0;
print(u, u + 1, u | 0);
