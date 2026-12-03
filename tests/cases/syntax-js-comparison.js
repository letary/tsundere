// A `.js` file is JavaScript, not TypeScript: `a < b > (c)` is two comparisons, not a call of
// `a` with a type argument.
const a = 1;
const b = 2;
const c = 3;
print(a < b > (c), a < b > c);
