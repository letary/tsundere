// Magnitudes where String(x) switches to the exponent form: >= 1e21 and < 1e-6.
print(1e21, 1.5e21, -1e25, 1e300, 1.7976931348623157e308);
print(1e-7, 1.5e-10, 2.5e-8, -3e-7, 5e-324, 1.2345e-20, 1 / 2147483647);
let tiny = 1;
for (let i = 0; i < 10; i++) tiny = tiny / 10;
let huge = 1;
for (let i = 0; i < 30; i++) huge = huge * 10;
print(tiny, huge, 1 / huge);
