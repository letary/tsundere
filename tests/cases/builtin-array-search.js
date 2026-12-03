// Array.prototype.indexOf and join. indexOf compares with ===: NaN is never found, -0 finds 0,
// strings by contents, objects by identity; fromIndex is ToIntegerOrInfinity, from the end when
// negative, clamped. join converts each element with ToString (undefined and null are empty) and
// an array that contains itself joins as empty there, as in V8.
const a = [1, 2, 3, 2, 1];
print(a.indexOf(2), a.indexOf(1), a.indexOf(4), a.indexOf(), [].indexOf(1), [].indexOf(undefined));
print(a.indexOf(2, 2), a.indexOf(2, 3), a.indexOf(2, 4), a.indexOf(1, -1), a.indexOf(1, -2), a.indexOf(3, -10));
print(a.indexOf(1, 5), a.indexOf(1, 100), a.indexOf(1, 1 / 0), a.indexOf(1, -1 / 0), a.indexOf(2, 0 / 0));
print(a.indexOf(2, 1.9), a.indexOf(2, -2.5), a.indexOf(2, "3"), a.indexOf(2, null), a.indexOf(2, true), a.indexOf(2, -0));
print(a.indexOf("2"), a.indexOf(2.0), a.indexOf(1.5 + 0.5));
print([0 / 0].indexOf(0 / 0), [0].indexOf(-0), [-0].indexOf(0), [1 / 0].indexOf(1 / 0), [-1 / 0].indexOf(1 / 0));
const s1 = "ab";
const s2 = "a" + "b";
print(["x", s1, "y"].indexOf(s2), ["x", "ab"].indexOf("a"), ["é", "日本"].indexOf("日" + "本"));
const o = { k: 1 };
print([{ k: 1 }, o].indexOf(o), [{ k: 1 }].indexOf({ k: 1 }), [o, o].indexOf(o, 1), [[1]].indexOf([1]));
print([undefined, null].indexOf(null), [undefined, null].indexOf(undefined), [null].indexOf(undefined));
print([false, 0, ""].indexOf(false), [false, 0, ""].indexOf(""), [false, 0, ""].indexOf(0), [true].indexOf(1));
const big = [];
for (let i = 0; i < 1000; i++) big.push(i * 2);
print(big.indexOf(1998), big.indexOf(999), big.indexOf(500, 251), big.indexOf(500, -750));
// join
print(a.join(), a.join("-"), a.join(""), a.join(", "), a.join(undefined), a.join(null), a.join(0));
print([].join(), [].join("x") === "", [7].join("-"), ["a"].join(), [""].join() === "", ["", ""].join());
print([undefined, null, 1, undefined].join(), [null].join() === "", [undefined, undefined].join("+"));
print([1.5, -0, 1e21, 1 / 0, 0 / 0, true, "s"].join(" "), [[1, 2], [3, [4, 5]]].join(";"));
print([{}, [], [[]], "x"].join("|"), [1, 2].join({}), [1, 2].join([3, 4]), ["日本", "é"].join("語"));
const cyc = [1, 2];
cyc.push(cyc);
print(cyc.join(), cyc.join("-"), "" + cyc, [cyc, 3].join("/"));
const outer = [1, [2, [3]]];
outer[1][1].push(outer);
print(outer.join(";"));
const mutual = [1];
const other = [mutual, 2];
mutual.push(other);
print(mutual.join("."), other.join("."));
// the cycles broken again, so that the arrays are freed (no cycle collector yet)
print(cyc.pop() === cyc, outer[1][1].pop() === outer, mutual.pop() === other, cyc.join());
let joined = "";
const words = [];
for (let i = 0; i < 100; i++) words.push("w" + i);
joined = words.join(",");
print(joined.length, joined.slice(0, 20));
// `this` undefined: V8 names indexOf, not join
const indexOf = [].indexOf;
const join = [].join;
try {
  indexOf(1);
} catch (e) {
  print(e.name, e.message);
}
try {
  join(",");
} catch (e) {
  print(e.name, e.message);
}
