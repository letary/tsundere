// replace / replaceAll with a string pattern: the first / every occurrence of ToString(pattern).
// A replacement string's $ patterns: $$ is "$", $& the match, $` what precedes it, $' what
// follows it; $1, $<name> and a lone $ stay as they are (no captures). A replacement function
// gets (match, position, string) and its result goes through ToString.
print("a-b-c".replace("-", "+"), "a-b-c".replaceAll("-", "+"), "abc".replace("x", "y"), "abc".replaceAll("x", "y"), "".replace("", "z"));
print("abc".replace("", "_"), "abc".replaceAll("", "_"), "".replaceAll("", "_"), "aaa".replaceAll("aa", "b"), "aaaa".replaceAll("aa", "b"));
print("abc".replace("b", "[$&]"), "abc".replace("b", "[$`]"), "abc".replace("b", "[$']"), "abc".replace("b", "[$$]"), "abc".replace("b", "$"));
print("abc".replace("b", "$1"), "abc".replace("b", "$01"), "abc".replace("b", "$<n>"), "abc".replace("b", "$x"), "abc".replace("b", "$$&"), "abc".replace("b", "$$$"));
print("abc".replace("b", "$&$&"), "x".replace("x", "$'$`"), "aXbXc".replaceAll("X", "<$`|$'>"), "aXbX".replaceAll("X", "$&$&"), "ab".replaceAll("", "$&."));
print("abc".replace("c", "[$']"), "abc".replace("a", "[$`]"), "abc".replaceAll("", "[$`]"));
// non-string arguments
print("a1b1".replace(1, 2), "anullb".replace(null, "-"), "a,b".replaceAll(",", undefined), "atrue".replace(true, false), "x".replace("x", 1.5));
print("undefined".replace(undefined, "u"), "1,2".replace([1, 2], "x"), "3".replace(3, [4, 5]), "aaa".replaceAll("a", null));
// replacement functions
const calls = [];
const r = "a-b-c".replaceAll("-", (m, pos, str) => {
  calls.push(m + "@" + pos + "/" + str);
  return "(" + pos + ")";
});
print(r, calls.join(" "));
print("abc".replace("b", (m) => m.toUpperCase()), "abc".replace("b", () => 42), "abc".replace("b", () => undefined), "abc".replace("b", () => null));
print("x".replace("y", () => "never"), "aaa".replaceAll("a", (m, i) => i), "abc".replace("", (m, i, s) => "[" + m + i + s + "]"));
print("abc".replace("b", () => "$&"), "a.b.c".replaceAll(".", () => "$$"));
// a function that throws: the exception passes through
try {
  "abc".replace("b", () => {
    throw new Error("boom");
  });
} catch (e) {
  print(e.name, e.message);
}
// a replacement that is not callable is converted to a string, objects included
print("abc".replace("b", {}), "abc".replaceAll("b", [1, 2]), "abc".replace("b", { f: 1 }).length);
print("".replace.length, "".replaceAll.length);
const holder = { replace: "".replace, replaceAll: "".replaceAll };
print(holder.replace("object", "thing"), holder.replaceAll("t", "T"));
const fns = [() => { const f = "".replace; return f("a", "b"); }, () => { const f = "".replaceAll; return f("a", "b"); }];
for (let i = 0; i < fns.length; i++) {
  try {
    fns[i]();
  } catch (e) {
    print(e.name, e.message);
  }
}
// slugify: lower case, trim, words joined by "-"
function slugify(title) {
  const words = title.toLowerCase().trim().replaceAll("&", " and ").replaceAll("'", "").split(" ");
  const kept = [];
  for (let i = 0; i < words.length; i++) if (words[i] !== "") kept.push(words[i]);
  return kept.join("-");
}
print(slugify("  Hello World  "), slugify("Rust & JavaScript: It's Fast"), slugify("ÜBER  Straße"), slugify(""));
