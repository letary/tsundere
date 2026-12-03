// ToNumber of the non-number primitives in arithmetic and relational operators.
print(true + 1, false * 3, null + 1, undefined + 1, true - true, null * 5);
print(1 < true, null >= 0, undefined < 1, undefined > 1, true > false);
let missing;
missing++;
print(missing, Math.sqrt(true), Math.sqrt(null), -true, -null);
