// Reference counts of strings: held in objects, arrays, cells and closures, overwritten,
// returned, used as keys and as values, and dropped. Long strings (past the size classes) and
// wide ones too. The stats executors require that nothing is live at the end.
function make(i) {
  return "item" + i;
}
const objs = [];
for (let i = 0; i < 2000; i++) objs.push({ name: make(i), tag: `t${i % 7}`, list: [make(i), "const"] });
let total = 0;
for (let i = 0; i < objs.length; i++) total += objs[i].name.length + objs[i].list[0].length;
for (let i = 0; i < objs.length; i += 2) objs[i].name = objs[i].tag + "!";
for (let i = 0; i < objs.length; i += 3) objs[i] = null;
print(total, objs[1].name, objs[2].name, objs[4].list);
// Cells and closures holding strings.
function counter(prefix) {
  let n = 0;
  let last = prefix;
  return () => {
    n++;
    last = prefix + n + last.length;
    return last;
  };
}
const fs = [];
for (let i = 0; i < 100; i++) fs.push(counter(`c${i}-`));
let out = "";
for (let i = 0; i < 100; i += 10) {
  fs[i]();
  out += fs[i]() + ";";
}
print(out);
// A string used as a key and stored as a value of the same object.
const dict = {};
for (let i = 0; i < 500; i++) {
  const key = "key" + (i % 50);
  dict[key] = key + "=" + i;
}
print(dict.key0, dict["key49"], dict[`key${7}`]);
// Long strings: built, held, replaced, dropped.
let long = "";
for (let i = 0; i < 300; i++) long += "ab";
const wideLong = long + "日本";
const holder = { a: long, b: [wideLong, long + long] };
print(long.length, wideLong.length, holder.b[1].length, holder.a === long, holder.b[0][600]);
holder.a = "short";
holder.b = null;
long = null;
// Strings returned through calls and compared.
function pick(i) {
  return i % 2 === 0 ? "even" : "odd";
}
let evens = 0;
for (let i = 0; i < 1000; i++) if (pick(i) === "even") evens++;
print(evens, holder.a, typeof holder.b);
// typeof results and single units in a loop.
let kinds = "";
const mixed = [1, "s", null, {}, [], true, undefined, pick];
for (let i = 0; i < mixed.length; i++) kinds += typeof mixed[i] + ",";
const word = "abcdef";
let chars = "";
for (let i = 0; i < word.length; i++) chars = word[i] + chars;
print(kinds, chars);
