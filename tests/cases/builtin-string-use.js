// String methods the way real code uses them: a title case, a word wrap, a template filler, a
// query string parser, initials, and counting with indexOf.
function titleCase(s) {
  const words = s.toLowerCase().split(" ");
  for (let i = 0; i < words.length; i++) {
    if (words[i].length > 0) words[i] = words[i].charAt(0).toUpperCase() + words[i].slice(1);
  }
  return words.join(" ");
}
print(titleCase("the QUICK brown fox"), titleCase(""), titleCase("élan vital"), titleCase("a  b"));

function wrap(text, width) {
  const words = text.split(" ");
  const lines = [];
  let line = "";
  for (let i = 0; i < words.length; i++) {
    const w = words[i];
    if (line.length > 0 && line.length + 1 + w.length > width) {
      lines.push(line);
      line = w;
    } else {
      line = line.length > 0 ? line + " " + w : w;
    }
  }
  if (line.length > 0) lines.push(line);
  return lines;
}
const wrapped = wrap("Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor", 20);
for (let i = 0; i < wrapped.length; i++) print("|" + wrapped[i].padEnd(20) + "|");

function fill(template, values) {
  let out = template;
  const keys = ["name", "count", "item"];
  for (let i = 0; i < keys.length; i++) out = out.replaceAll("{" + keys[i] + "}", String(values[keys[i]]));
  return out;
}
print(fill("Hi {name}, you have {count} {item}s. Bye {name}!", { name: "Ann", count: 3, item: "apple" }));

function parseQuery(q) {
  const out = [];
  const query = q.startsWith("?") ? q.slice(1) : q;
  if (query === "") return out;
  const pairs = query.split("&");
  for (let i = 0; i < pairs.length; i++) {
    const at = pairs[i].indexOf("=");
    const key = at < 0 ? pairs[i] : pairs[i].substring(0, at);
    const value = at < 0 ? "" : pairs[i].substring(at + 1).replaceAll("+", " ");
    out.push(key + "=>" + JSON_like(value));
  }
  return out;
}
function JSON_like(v) {
  return '"' + v.replaceAll("\\", "\\\\").replaceAll('"', '\\"') + '"';
}
print(parseQuery("?a=1&b=two+words&flag&c=&d=x=y").join("; "), parseQuery("").length, parseQuery("?").length);

function initials(name) {
  const parts = name.trim().split(" ");
  let out = "";
  for (let i = 0; i < parts.length; i++) if (parts[i] !== "") out += parts[i].at(0).toUpperCase();
  return out;
}
print(initials("  ada   lovelace "), initials("grace brewster murray hopper"), initials("élise"));

function count(hay, needle) {
  let n = 0;
  let at = hay.indexOf(needle);
  while (at >= 0) {
    n++;
    at = hay.indexOf(needle, at + needle.length);
  }
  return n;
}
print(count("the cat sat on the mat with the hat", "the"), count("aaaa", "aa"), count("abc", "d"), "banana".split("a").length - 1);
const csv = "name,qty,price\nwidget,3,2.50\ngadget,10,0.99\n";
const rows = csv.trimEnd().split("\n");
let total = 0;
for (let i = 1; i < rows.length; i++) {
  const f = rows[i].split(",");
  total += Number(f[1]) * parseFloat(f[2]);
}
print(rows.length - 1, "rows, total", total.toFixed(2), rows[0].toUpperCase().replaceAll(",", " | "));
