// Empty matches: an exec loop with g sees each empty match once (the caller moves lastIndex on),
// match / matchAll / replace / replaceAll step over one by one unit (a whole pair with u), split
// skips an empty match where the last part ended and at the end of the string.
const j = (v) => JSON.stringify(v);
const re = /x*/g;
const seen = [];
for (let i = 0; i < 10; i++) {
  const m = re.exec("axxb");
  if (m === null) break;
  seen.push(m.index + ":" + m[0]);
  if (m[0] === "") re.lastIndex++;
}
print(seen.join(" "));
print(j("axxb".match(/x*/g)), j("abc".match(/(?:)/g)), j("".match(/(?:)/g)), j("".match(/x/g)));
print(j([..."abc".matchAll(/(?:)/g)].map((m) => m.index)), j([..."axxb".matchAll(/x*/g)].map((m) => m.index + m[0])));
print("abc".replace(/(?:)/g, "-"), "abc".replace(/x*/g, "-"), "abc".replaceAll(/b*/g, "."), "".replace(/(?:)/g, "!"), "abc".replace(/$/g, "!"));
print("a\nb\nc".replace(/^/gm, "> "), "a\nb".replace(/$/gm, ";"), j("a\nb\n".match(/^.*$/gm)), j("a\nb".split(/^/m)));
print(j("abc".split(/(?:)/)), j("abc".split(/x*/)), j("abc".split(/(x*)/)), j("abc".split(/$/)), j("abc".split(/^/)), j("ab".split(/(?=b)/)));
print(j("a1b".split(/\d*/)), j("a1b".split(/(\d*)/)), j("".split(/(?:)/)), j("".split(/a?/)), j("x".split(/x?/)));
// lookarounds are empty too
print("1234567".replace(/\B(?=(\d{3})+(?!\d))/g, ","), j("aXbXc".split(/(?<=X)/)), "abc".replace(/(?<=b)/g, "|"));
// a sticky empty match does not move lastIndex past the string
const y = /(?:)/y;
y.lastIndex = 3;
print(y.test("abc"), y.lastIndex, y.test("abc"), y.lastIndex);
y.lastIndex = 4;
print(y.test("abc"), y.lastIndex);
