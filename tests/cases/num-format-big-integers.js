// Integral doubles past 2^53 and below 1e21: String(x) gives the shortest digits that round-trip,
// then zeros.
let p = 1;
for (let i = 0; i < 60; i++) p = p * 2;
print(p, p * 8, p * 16);
print(123456789012345680000, 999999999999999900000, 2147483647 * 2147483647, -2147483648 * 2147483647);
print(9007199254740993 + 2, 1e17 + 1, 3 * 1e18);
