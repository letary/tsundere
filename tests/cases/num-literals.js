// Numeric literal forms, and literals that are int32 vs double.
print(0xff, 0xFFFFFFFF, 0x7fffffff, 0o17, 0b1011, 1_000_000, 0x1_0000);
print(1e3, 2.5e1, 0.1e1, 5., .5, 1e0, 100e-2);
print(2147483647, 2147483648, -2147483648, -2147483649, 0x80000000, -0x80000000);
print(1e3 === 1000, 0x10 === 16, 0b11 === 3, .5 + .5 === 1, 2147483648 - 1 === 2147483647);
// a literal next to an int / a double keeps its value
const i = 7;
const d = 7.5;
print(i + 0.5, d + 1, i * 1.5, d * 2, i - 0.25, 0.5 - i, 1 - d);
print(i + 2147483647, i * 1e9, d * 1e9, i - 3000000000);
// a negative literal folded at compile time and a negated variable
const k = -5;
const nk = -k;
print(k, nk, -k === 5, -(-k), - -k);
