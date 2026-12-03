// One-unit strings, made every way a program can make one: an index, `charAt`, `at`,
// `String.fromCharCode` with one argument, `split("")`, `for..of`, spread, `slice`, a concatenation
// with "", a template literal, a case mapping, JSON. The Latin-1 ones are shared cells in the VM,
// which nothing in JS can tell from fresh ones: they compare by content, order by unit, work as
// keys (also after one of them was used as a key), and the wide ones (above U+00FF) behave the same.
const src = "aéÿ\u0000\u0080ZĀ€😀";
const ways = [];
for (let i = 0; i < src.length; i++) {
  const c = src.charCodeAt(i);
  const made = [
    src[i],
    src.charAt(i),
    src.at(i),
    src.at(i - src.length),
    String.fromCharCode(c),
    src.split("")[i],
    src.slice(i, i + 1),
    src.substring(i + 1, i),
    src.substr(i, 1),
    "" + src[i],
    src[i] + "",
    `${src[i]}`,
    JSON.parse(JSON.stringify(src[i])),
    String(src[i]),
  ];
  ways.push(made.every((m) => m === made[0] && m.length === 1 && m.charCodeAt(0) === c));
}
print(ways.join(","));

// Iteration goes by code point: the pair is one value of two units, the rest one unit each.
const iterated = [];
for (const ch of src) iterated.push(ch.length + ":" + ch.charCodeAt(0));
print(iterated.join(" "));
const spread = [..."hé!"];
print(spread.length, spread[0] === "h", spread[1] === "é", spread[2] === "!");

// Equality and order between one-unit strings from different sources.
const x = "xyz"[0];
const y = String.fromCharCode(120);
const z = "x";
print(x === y, y === z, x === z, x !== "y", x < "y", "y" > x, x <= y, x >= y, x < "xa", "" < x);
print("a"[0] === "b"[0], "é" === "eé"[1], "Ā" === "Āx"[0], "Ā" > "ÿ");
print(["a", "b", "c"].indexOf("cab"[1]), ["a", "b", "c"].includes("q"[0]), Object.is("a", "ba"[1]));

// As keys: the same property whichever way the key was made, before and after a key was used.
const o = {};
o["k"] = 1;
o["kk"[1]] += 1;
o[String.fromCharCode(107)] += 1;
for (const ch of "kkk") o[ch] += 1;
print(o.k, Object.keys(o).length, "k" in o, "kq"[0] in o, o["q"[0]]);
const keys = {};
for (const ch of "hello world") keys[ch] = (keys[ch] ?? 0) + 1;
print(JSON.stringify(keys));

// Case mapping one unit; a wide unit mapped to a narrow one and back.
print("a".toUpperCase(), "A".toLowerCase(), "é".toUpperCase() === "É", "ā".toUpperCase() === "Ā");
print("Ÿ".toLowerCase() === "ÿ", "ÿ".toUpperCase() === "Ÿ", "ß".toUpperCase());

// A switch over characters (strict equality against one-unit constants).
function kind(c) {
  switch (c) {
    case " ":
      return "space";
    case "+":
    case "-":
      return "sign";
    case "é":
      return "e-acute";
    case "€":
      return "euro";
    default:
      return c >= "0" && c <= "9" ? "digit" : "other";
  }
}
const kinds = [];
for (const c of " +-7xé€") kinds.push(kind(c));
print(kinds.join(","));

// The empty string, made every way.
const empties = ["", "abc".slice(1, 1), "a".substring(1), String.fromCharCode(), "".concat(), [""].join(), `${""}`, "ab".split("ab")[0]];
print(empties.every((e) => e === "" && e.length === 0), empties.length);
