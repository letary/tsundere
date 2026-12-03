// String.prototype.split with a string separator: the parts between its occurrences, at most
// ToUint32(limit) of them (0: none); "" splits into code units (a surrogate pair into two); an
// undefined separator gives the whole string; ToString of anything else.
const show = (a) => a.length + ":" + a.join("|");
print(show("a,b,c".split(",")), show("a,b,c".split(", ")), show("a,,b,".split(",")), show(",".split(",")), show("".split(",")));
print(show("a,b,c".split(",", 2)), show("a,b,c".split(",", 0)), show("a,b,c".split(",", 1)), show("a,b,c".split(",", 3)), show("a,b,c".split(",", 99)));
print(show("abc".split("")), show("abc".split("", 2)), show("".split("")), show("a😀".split("")), "a😀".split("")[1].charCodeAt(0));
print(show("abc".split()), show("abc".split(undefined, 0)), show("".split()), show("a b".split(undefined)), show("aundefinedb".split("undefined")));
print(show("a1b1c".split(1)), show("anullb".split(null)), show("atrueb".split(true)), show("a,b".split([","])), show("1.5x1.5".split(1.5)));
// the limit is ToUint32: negative wraps around, fractions truncate, NaN is 0
print(show("a,b,c".split(",", -1)), show("a,b,c".split(",", 2.9)), show("a,b,c".split(",", NaN)), show("a,b,c".split(",", 4294967297)), show("a,b,c".split(",", "2")));
print(show("a,b,c".split(",", Infinity)), show("a,b,c".split(",", -4294967295)), show("a,b,c".split(",", null)), show("a,b,c".split(",", undefined)));
// separators longer than one unit, overlapping, at the ends
print(show("aaaa".split("aa")), show("aaa".split("aa")), show("--a--b--".split("--")), show("abc".split("abc")), show("abc".split("abcd")));
print(show("日本語と日本".split("日本")), show("x😀y😀z".split("😀")), show("é,é".split(",")), "a\nb\r\nc".split("\n").length);
print("".split.length, typeof "a".split(",")[0], "a,b".split(",").length);
const holder = { split: "".split };
print(show(holder.split(" ")));
try {
  const f = "".split;
  f(",");
} catch (e) {
  print(e.name, e.message);
}
// a CSV line, quoted fields aside: split, trim, convert
const line = " 42 , 3.5,hello , -7, ,1e3";
const cells = line.split(",");
const out = [];
for (let i = 0; i < cells.length; i++) {
  const t = cells[i].trim();
  out.push(t === "" ? "(empty)" : isNaN(t) ? '"' + t + '"' : Number(t) * 2);
}
print(out.join(" "));
