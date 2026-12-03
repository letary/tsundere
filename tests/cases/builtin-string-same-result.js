// String methods whose result has the receiver's content: a case mapping of text already in that
// case, a trim with nothing to trim, a slice of everything, a padding to a length the string
// has, `repeat(1)`, `concat()`, a replace that finds nothing. The VM may give back the receiver's
// own string there, which JS cannot observe: the results compare, key and append like new ones,
// and appending to a result leaves the receiver as it was.
const words = ["alpha", "Beta", "GAMMA", "d3lta", "", "été", "ÉTÉ", "日本", "straße", "ΣΣ"];
for (const w of words) {
  const lower = w.toLowerCase();
  const upper = w.toUpperCase();
  print(JSON.stringify(w), JSON.stringify(lower), JSON.stringify(upper), lower === w, upper === w, lower.length, upper.length);
}

const s = "keep";
const results = [
  s.toLowerCase(),
  s.trim(),
  s.trimStart(),
  s.trimEnd(),
  s.slice(0),
  s.slice(0, 4),
  s.slice(-4),
  s.substring(0),
  s.substring(4, 0),
  s.substr(0),
  s.padStart(2),
  s.padEnd(4, "x"),
  s.padStart(10, ""),
  s.repeat(1),
  s.concat(),
  s.replace("zz", "y"),
  s.replaceAll("zz", "y"),
  s.toWellFormed(),
  s.toString(),
  s.valueOf(),
  String(s),
  `${s}`,
  s + "",
  "" + s,
];
print(results.every((r) => r === s), results.length);
const appended = results.map((r) => {
  r += "!";
  return r;
});
print(s, appended.every((r) => r === "keep!"), results.every((r) => r === "keep"));

// A result used as a key, then the receiver, then an appended result.
const o = {};
const key = "name";
o[key.toLowerCase()] = 1;
o[key.trim()] += 1;
o[key] += 1;
let other = key.slice(0);
other += "2";
o[other] = 5;
print(o.name, o.name2, Object.keys(o).join(","), key);

// Trims and case mappings that do change the string.
print(JSON.stringify("  a b  ".trim()), JSON.stringify("\t\na".trimStart()), JSON.stringify("a  ".trimEnd()), "MiXeD".toLowerCase(), "MiXeD".toUpperCase());

// Padding: Latin-1 text and filler (built in place), a wide filler or text, fillers cut short.
print("7".padStart(4, "0"), "ab".padEnd(7, "xyz"), "ab".padStart(7, "xyz"), "x".padEnd(3, "é"), "x".padStart(5, "éÿ"));
print("x".padEnd(4, "Ā") === "xĀĀĀ", "Ā".padStart(3, "ab") === "abĀ", "Ā".padEnd(4, "€").length);
print(JSON.stringify("".padStart(3)), JSON.stringify("".padEnd(2, "ab")), "abc".padStart(3, "z"), "abc".padEnd(5).length);
