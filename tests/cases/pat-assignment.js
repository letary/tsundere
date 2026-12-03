// Destructuring assignment: swaps through arrays, member targets (the object and key evaluated
// before the value is read), the expression's value (its right side), nested patterns, defaults,
// holes and rest, chained assignments, an assignment in a condition, and the order of effects.
let a = 1;
let b = 2;
[a, b] = [b, a];
print(a, b);
let c = 3;
[a, b, c] = [c, a, b];
print(a, b, c);
const o = { x: 0, y: 0 };
const arr = [0, 0, 0];
let i = 0;
[o.x, o["y"], arr[i++], arr[i++]] = [10, 20, 30, 40];
print(o.x, o.y, arr.join(), i);
({ p: o.x, q: arr[2] = "dflt" } = { p: "P" });
print(o.x, arr[2]);
let value = ([a, b] = [7, 8]);
print(value.join(), a, b);
value = { k: 1 };
let k;
const got = ({ k } = value);
print(got === value, k);
let n1, n2, n3, r;
[n1, [n2, { n3 }], ...r] = [1, [2, { n3: 3 }], 4, 5];
print(n1, n2, n3, r.join());
let h1, h2;
[, h1, , h2] = "wxyz";
print(h1, h2);
let o1, rest;
({ o1, ...rest } = { o1: 1, o2: 2, o3: 3 });
print(o1, rest.o2, rest.o3);
// Chained: the inner assignment's value is its right side.
let c1, c2, c3;
[c1] = [c2, c3] = [5, 6];
print(c1, c2, c3);
// The order of effects: the target's object and key, then the value, then the default.
let log = "";
function t(name, v) {
  log += name + " ";
  return v;
}
const target = {};
[t("obj1", target)[t("key1", "a")] = t("default1", "D"), t("obj2", target)[t("key2", "b")]] = t("source", [undefined, "B"]);
print(log.slice(0, log.length - 1), target.a, target.b);
// A default that assigns a variable read later by the pattern.
let later = "old";
let x1, x2;
[x1 = (later = "new"), x2 = later] = [];
print(x1, x2, later);
// In a condition and a loop test.
let q;
const items = [[1, 2], [3, 4]];
let sum = 0;
let idx = 0;
while (([q] = items[idx++] || [0])[0] > 0) sum += q;
print(sum);
