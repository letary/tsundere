// Division is always in doubles; an integral quotient prints and compares like an int.
const a = 6;
const b = 3;
const q = a / b;
print(q, q === 2, q + 1, q * q, q - 2, (q - 2) === 0);
print(7 / 2, -7 / 2, 1 / 3, 2 / 3, 10 / 4, -1 / 8, 1 / 1024, 22 / 7);
print(1 / 0, -1 / 0, 0 / 0, 1 / -0, -1 / -0, 0 / 5);
const big = 2147483647;
print(big / 1, big / -1, -2147483648 / -1, big / 2, 1000000 / big);
// constant divisor (DivK)
function half(x) { return x / 2; }
function tenth(x) { return x / 10; }
print(half(5), half(-5), half(4), tenth(1), tenth(3), tenth(-25));
let x = 1;
for (let i = 0; i < 5; i++) x /= 3;
print(x, x * 243);
let y = 100;
y /= 8;
print(y);
// an integral quotient used as an int: index, loop bound, bitwise
const arr = [10, 20, 30];
print(arr[q], arr[4 / 2], arr[3 / 3], (q | 0) === 2, q << 3);
let count = 0;
for (let i = 0; i < 12 / 4; i++) count++;
print(count);
