// Template literals: no substitution, substitutions of every kind (ToString of each), nested
// templates, escapes and literal newlines, substitutions at the ends and next to each other, and
// the order: each substitution is converted before the next one is evaluated.
print(`plain`, ``, `${1}`, `${""}`, `a${1}b${2}c`, `${1}${2}${3}`, `${"x"}${""}${"y"}`);
print(`${true} ${false} ${null} ${undefined} ${0.5} ${-0} ${0 / 0} ${1e21}`);
print(`${{}} ${[]} ${[1, [2, 3]]} ${[null, undefined]}`);
const name = "world";
const n = 3;
print(`hello ${name}!`, `${n} * ${n} = ${n * n}`, `${n > 2 ? "big" : "small"}`, `${name + name}`);
print(`outer ${`inner ${n} ${`deepest ${name}`}`} end`);
print(`tab\tnew\\n \u{1F600} \x41 \` \${not} $`, `$${n}`, `{${n}}`);
print(`two
lines`);
print(`日本${"語"}`, `${"é"}${"😀"}`.length, `${"a"}😀`.length);
// Evaluation order: a later substitution mutates the array an earlier one shows.
const arr = [1, 2];
print(`${arr}|${arr.push(3)}|${arr}`);
let i = 0;
print(`${i}${i++}${i}${(i += 10)}${i}`);
function tag(x) {
  print("eval", x);
  return x;
}
print(`[${tag("a")}][${tag("b")}]`);
let built = "";
for (let k = 0; k < 4; k++) built = `${built}${k}:`;
print(built, built.length);
const obj = { label: "L", v: 7 };
print(`${obj.label}=${obj.v}`, `${obj["label"]}${[10, 20][1]}`);
print(typeof `x`, typeof `${1}`, `${1}` === "1", `a${"b"}c` === "abc");
