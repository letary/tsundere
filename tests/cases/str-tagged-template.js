// Tagged templates: the tag is called with the strings (cooked, with the raw ones as `raw`)
// and then the values.
function show(strings, ...values) {
  return JSON.stringify([Array.from(strings), Array.from(strings.raw), values]);
}
const a = 1, b = "two";
console.log(show`plain`);
console.log(show`x${a}y${b}z`);
console.log(show`${a}${b}`);
console.log(show`line\nbreak \u0041 \ ${a + 1} tab\t`);
console.log(show``);
// The same strings object every time the same place runs; another place has its own.
const seen = new Set();
function site(strings) { seen.add(strings); return strings; }
function twice(v) { return site`a${v}b`; }
console.log(twice(1) === twice(2), twice(1) === site`a${1}b`, seen.size, Array.isArray(twice(0)), twice(0).raw.length);
// A method as the tag gets its receiver; a tag can return anything, a function included.
const obj = { name: "obj", tag(strings, v) { return this.name + ":" + strings[0] + v; } };
console.log(obj.tag`hello ${42}`, obj["tag"]`x${1}`);
const curry = (s) => (t) => s[0] + "+" + t[0];
console.log(curry`first``second`);
// String.raw is the standard tag.
console.log(String.raw`a\nb${a}\t`, String.raw`C:\dir\${b}`.length);
// Values are evaluated in order, after the tag.
const order = [];
const tag = (order.push("tag"), (s, ...v) => v.join());
console.log(tag`${order.push("first")}${order.push("second")}`, order.join());
// Inside a function of a function, and in a loop: one object per place.
const inner = () => () => site`deep`;
const objs = [];
for (let i = 0; i < 3; i++) objs.push(inner()());
console.log(objs[0] === objs[1] && objs[1] === objs[2]);
