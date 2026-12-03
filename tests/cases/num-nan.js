// NaN: every ordered comparison is false and its negation true, NaN !== NaN. Checked as values,
// as conditions, with registers on both sides (the swapped forms) and with constants.
const nan = 0 / 0;
const one = 1;
print(nan, nan === nan, nan !== nan, nan === 0, nan !== 0);
print(nan < one, nan > one, nan <= one, nan >= one, one < nan, one > nan, one <= nan, one >= nan);
print(nan < 1, nan > 1, nan <= 1, nan >= 1, 1 < nan, 1 > nan, 1 <= nan, 1 >= nan);
print(!(nan < one), !(nan > one), !(nan <= one), !(nan >= one));
let c = 0;
if (nan < one) c += 1;
if (nan > one) c += 2;
if (nan <= one) c += 4;
if (nan >= one) c += 8;
if (one < nan) c += 16;
if (one > nan) c += 32;
if (one <= nan) c += 64;
if (one >= nan) c += 128;
if (nan === nan) c += 256;
print(c);
c = 0;
if (!(nan < one)) c += 1;
if (!(nan > one)) c += 2;
if (!(nan <= one)) c += 4;
if (!(nan >= one)) c += 8;
if (!(nan < 1)) c += 16;
if (!(nan > 1)) c += 32;
if (!(nan <= 1)) c += 64;
if (!(nan >= 1)) c += 128;
if (nan !== nan) c += 256;
print(c);
// a loop whose test is NaN runs zero times, whatever the operator
let n = 0;
for (let i = nan; i < 10; i++) n++;
for (let i = nan; i > -10; i--) n++;
for (let i = nan; i <= 10; i++) n++;
let w = nan;
while (w >= 0) {
  n++;
  w = -1;
}
print(n);
// NaN from other sources, and NaN is falsy
const inf = 1 / 0;
print(inf - inf, 0 * inf, inf / inf, Math.sqrt(-1), -nan, nan * 0, nan + 1);
print(nan ? 1 : 2, !nan, nan && 5, nan || 7, (inf - inf) || 8);
const nan2 = -(inf - inf);
print(nan2 === nan2, nan2 < 0, nan2 >= 0);
