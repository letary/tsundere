// Doubles in the range where String(x) has no exponent: shortest round-trip digits.
print(0.1 + 0.2, 1 / 3, 2 / 3, 0.5, 1.5, -0.25, 3.14159, 123.456, -987.654321);
print(0.1 * 3, 1.1 * 1.1, 100 * 1.1, 0.7 + 0.1, 4.35 * 100, 1 - 0.9);
print(1e-6, 1.5e-6, 0.000123, 0.001, 123456789.123, 1e15 + 0.125, 4503599627370495.5);
print(Math.sqrt(2), Math.sqrt(3), Math.sqrt(0.5), 1 / 7, 22 / 7, 355 / 113);
// integral doubles up to 2^53 print as integers
print(2147483648, -2147483649, 4294967296, 1e15, 1e16, 3e9 * 3e5);
let p = 1;
for (let i = 0; i < 53; i++) p = p * 2;
print(p, p - 1, -p, p / 2, 1e20, 123e18);
print(5e-1, 25e-2, 2.5e1, 1e0, 0.1e1, 100e-2);
