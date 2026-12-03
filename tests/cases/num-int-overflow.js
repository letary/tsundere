// int32 arithmetic that leaves the int32 range continues in doubles: it never wraps.
const max = 2147483647;
const min = -2147483648;
print(max + 1, max + max, min - 1, min + min);
print(max - min, min - max, max - -1, min - 1 + 1);
print(max * 2, min * 2, min * -1, max * -1, -1 * min);
print(65536 * 32768, 65536 * 65536, 46341 * 46341, 46340 * 46340, -46341 * 46341);
// products past 2^53 are rounded doubles: compare instead of printing them
print(max * max === 4611686014132420609, min * min === 4611686018427387904, min * min / 4294967296);

// compound assignment and the constant forms (AddI, SubI, AddK, MulK) at the limits
let x = max;
x += 1;
print(x);
let y = min;
y -= 1;
print(y);
function addOne(v) { return v + 1; }
function subOne(v) { return v - 1; }
function addBig(v) { return v + 1000000000; }
function subBig(v) { return v - 2000000000; }
function mulK(v) { return v * 3; }
print(addOne(max), subOne(min), addBig(max), addBig(-max), subBig(min), subBig(max));
print(mulK(max), mulK(min), mulK(715827882), mulK(715827883), mulK(-715827883));

// back into the int32 range after an excursion, and equal to the int
const up = max + 1;
print(up - 1, up - 1 === max, up === 2147483648, min - 1 + 1 === min);
let acc = 0;
for (let i = 0; i < 10; i++) acc = acc + 1000000000;
print(acc, acc - 9000000000, acc / 10);
