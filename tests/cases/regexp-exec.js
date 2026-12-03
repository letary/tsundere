// exec and test: the result array (match, captures, index, input, groups), lastIndex read with
// ToLength and ignored without g / y, written back after a match with g / y and reset to 0 when
// there is none; y matches only at lastIndex; a tokenizer loop with a sticky regex.
const show = (m) => (m === null ? "null" : JSON.stringify([...m]) + " @" + m.index + " in " + JSON.stringify(m.input) + " groups=" + m.groups);
const plain = /o/;
plain.lastIndex = 5;
print(show(plain.exec("foo boo")), plain.lastIndex, show(plain.exec("xyz")), plain.lastIndex);

const g = /o+/g;
const out = [];
let m;
while ((m = g.exec("foo boo zoooo")) !== null) out.push(m[0] + "@" + m.index + ">" + g.lastIndex);
print(out.join(" "), g.lastIndex);
g.lastIndex = 100;
print(show(g.exec("foo")), g.lastIndex);
g.lastIndex = -5;
print(show(g.exec("foo")), g.lastIndex);
g.lastIndex = 2.9;
print(show(g.exec("foo")), g.lastIndex);
g.lastIndex = "1";
print(show(g.exec("foo")), g.lastIndex);
g.lastIndex = NaN;
print(show(g.exec("foo")), g.lastIndex);
g.lastIndex = 3;
print(show(g.exec("foo")), g.lastIndex);
const calls = [];
g.lastIndex = { valueOf() { calls.push("valueOf"); return 1; } };
print(show(g.exec("foo")), g.lastIndex, calls.join());
plain.lastIndex = { valueOf() { calls.push("plain"); return 0; } };
print(show(plain.exec("o")), calls.join(), typeof plain.lastIndex);

const y = /\d+/y;
print(show(y.exec("12ab34")), y.lastIndex, show(y.exec("12ab34")), y.lastIndex);
y.lastIndex = 4;
print(show(y.exec("12ab34")), y.lastIndex, show(y.exec("12ab34")), y.lastIndex);
const gy = /a/gy;
print(gy.test("aab"), gy.lastIndex, gy.test("aab"), gy.lastIndex, gy.test("aab"), gy.lastIndex);
print("aab".replace(/a/gy, "X"), "baa".replace(/a/gy, "X"), "aXa".match(/a/gy));

// test advances lastIndex with g
const t = /x/g;
print(t.test("xx"), t.lastIndex, t.test("xx"), t.lastIndex, t.test("xx"), t.lastIndex);
print(/^\s*$/.test("   "), /^\s*$/.test(" a "), /colou?r/i.test("COLOR"), /\bcat\b/.test("concat"), /\bcat\b/.test("a cat!"));
// exec and test convert their argument
print(show(/1/.exec(213)), /null/.test(null), /undefined/.test(), show(/b/.exec({ toString() { return "abc"; } })));

// a sticky tokenizer
function tokens(src) {
  const re = /\s*(?:(\d+\.?\d*)|([A-Za-z_]\w*)|(==|[-+*\/=();]))/y;
  const out = [];
  let at = 0;
  while (at < src.length) {
    re.lastIndex = at;
    const m = re.exec(src);
    if (m === null) break;
    out.push(m[1] !== undefined ? "num:" + m[1] : m[2] !== undefined ? "id:" + m[2] : "op:" + m[3]);
    at = re.lastIndex;
  }
  return out.join(" ");
}
print(tokens("x = 3.5 * (y + 12);"), tokens("a==b  c"), tokens(""));
// a global regex shared by two strings: lastIndex carries over
const shared = /\w/g;
print(shared.exec("ab")[0], shared.lastIndex, shared.exec("xyz")[0], shared.lastIndex);
