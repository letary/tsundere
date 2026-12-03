// A long concatenation loop at module level, where each `+=` copies the whole string (the module
// slot and the register both hold it; a local is appended to in place: str-append.js), so this is
// also the quadratic case. Latin-1 and wide, characters read back by index, the results compared.
let s = "";
for (let i = 0; i < 20000; i++) s += i % 10;
print(s.length, s[0], s[9], s[19999], s[12345]);
let w = "";
for (let i = 0; i < 5000; i++) w += i % 2 === 0 ? "日" : "a";
print(w.length, w[0], w[1], w[4999]);
let digits = 0;
for (let i = 0; i < s.length; i += 7) digits += +s[i];
print(digits);
let again = "";
for (let i = 0; i < 2000; i++) again = again + "0123456789";
print(again === s, again.length === s.length, again < s, again + "" === again);
const parts = [];
for (let i = 0; i < 1000; i++) parts.push(`${i}`);
let joined = "" + parts;
print(joined.length, joined[0], joined[joined.length - 1]);
