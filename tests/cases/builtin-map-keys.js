// Map keys of every kind, compared by SameValueZero: NaN is NaN, -0 is 0 (and is kept as +0),
// strings by content whatever cell holds them, objects and symbols by identity; integers stored
// as doubles find the same entry.
const m = new Map();
const o1 = {};
const o2 = {};
const f = () => 1;
const s1 = Symbol("s");
const s2 = Symbol("s");
const keys = [1, "1", NaN, 0, true, null, undefined, o1, o2, f, s1, s2, "", 1.5, -1, 2 ** 40, Infinity];
keys.forEach((k, i) => m.set(k, i));
print(m.size);
print(m.get(1), m.get("1"), m.get(NaN), m.get(0 / 0), m.get(-0), m.get(0), m.get(true), m.get(null), m.get(undefined));
print(m.get(o1), m.get(o2), m.get({}), m.get(f), m.get(s1), m.get(s2), m.get(Symbol("s")), m.get(""), m.get(1.5));
print(m.get(-1), m.get(2 ** 40), m.get(1099511627776), m.get(Infinity), m.get(-Infinity), m.get("NaN"), m.get(false));

// -0 is stored as +0.
const z = new Map([[-0, "minus zero"]]);
print(1 / [...z.keys()][0], z.get(0), z.get(-0), z.has(-0));
const zs = new Set([-0]);
print(1 / [...zs][0], zs.has(0));

// Integers that come out of arithmetic as doubles.
const n = new Map([[3, "three"], [1, "one"]]);
const three = 1.5 * 2;
const one = 0.25 * 4;
print(n.get(three), n.get(one), n.get(Math.sqrt(9)), n.get(parseFloat("3.0")), n.has(3.0000000000000004));
n.set(three, "THREE");
print(n.size, n.get(3));

// Strings equal by content, made in different ways.
const strs = new Map();
strs.set("abc", 1);
const built = "ab" + "c";
const sliced = "xxabcxx".slice(2, 5);
const joined = ["a", "b", "c"].join("");
print(strs.get(built), strs.get(sliced), strs.get(joined), strs.get(String.fromCharCode(97, 98, 99)), strs.get("ab"));
// Wide strings (a unit above 255) and their narrow parts.
const wide = "ābĀ";
strs.set(wide, "wide");
strs.set("été", "latin1");
print(strs.get("ā" + "b" + "Ā"), strs.get(("z" + wide).slice(1)), strs.get("été"), strs.get("é" + "t" + "é"));
print(strs.get(("Āété").slice(1)), strs.has("āb"));
// Longer keys, past the hash's 4-unit words.
const long = new Map();
for (let i = 0; i < 20; i++) long.set("key-number-" + i + "-end", i);
let found = 0;
for (let i = 0; i < 20; i++) found += long.get(["key", "number", String(i), "end"].join("-"));
print(long.size, found, long.get("key-number-3-en"), long.get("key-number-3-end "));

// Set and has with the same keys.
const set = new Set(keys);
print(set.size, set.has(NaN), set.has(-0), set.has("1"), set.has(2), set.has(o1), set.has({}), set.has(s2), set.has(undefined));
set.add(NaN).add(0).add("1");
print(set.size);

// Objects of other kinds as keys: arrays, functions, maps.
const a = [1, 2];
const inner = new Map();
const kinds = new Map([[a, "array"], [inner, "map"], [Map, "Map"], [print, "print"]]);
print(kinds.get(a), kinds.get([1, 2]), kinds.get(inner), kinds.get(Map), kinds.get(print));
