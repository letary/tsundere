// Math.random: numbers in [0, 1), spread over the interval. The values differ between engines
// (this one starts from a fixed seed), so only their properties are printed.
let min = 1;
let max = 0;
let sum = 0;
const buckets = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
let distinct = true;
let last = -1;
const n = 20000;
for (let i = 0; i < n; i++) {
  const x = Math.random();
  if (typeof x !== "number" || !(x >= 0 && x < 1)) print("out of range", x);
  if (x === last) distinct = false;
  last = x;
  min = Math.min(min, x);
  max = Math.max(max, x);
  sum += x;
  buckets[Math.floor(x * 10)]++;
}
let even = true;
for (let i = 0; i < 10; i++) if (buckets[i] < n / 10 - 400 || buckets[i] > n / 10 + 400) even = false;
print(min < 0.001, max > 0.999, Math.abs(sum / n - 0.5) < 0.01, even, distinct, Math.random.length, typeof Math.random("ignored"));
// a shuffle and a pick: every element is still there once
const deck = [];
for (let i = 0; i < 52; i++) deck.push(i);
for (let i = deck.length - 1; i > 0; i--) {
  const j = Math.floor(Math.random() * (i + 1));
  const tmp = deck[i];
  deck[i] = deck[j];
  deck[j] = tmp;
}
let check = 0;
for (let i = 0; i < deck.length; i++) check += deck[i];
const die = 1 + Math.floor(Math.random() * 6);
print(deck.length, check, die >= 1 && die <= 6, Number.isInteger(die));
