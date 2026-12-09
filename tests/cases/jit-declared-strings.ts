// @jit: mixed, add, more, anyCat, less, anyLess, numAsStr
// A sum or a relational compare on any values is compiled for two numbers and leaves for anything
// else (a function that leaves there again is compiled again with its sums generic), unless the
// source declares an operand a string (a string, a literal, a template, a sum with a string in
// it): then it is compiled with every case, and leaves for none. The results are the same for
// strings and numbers declared or not, a declared string that holds a number, sums of numbers in
// the same function, before and after.
class Log { text: string = ""; add(v: unknown): void { for (let i = 0; i < 2; i++) this.text += v } }
function mixed(s: string, a: any[]): string {
  let t = s, n = 0, m = 1
  for (let i = 0; i < a.length; i++) { n = n + a[i]; t = t + a[i] + "," + n; m = m * 2 + a[i] }
  return t + `|${n}` + "|" + (n + m)
}
function field(l: Log, v: unknown): string { l.add(v); return l.text }
function closure(s: string): () => string { let r = s; function more(): string { for (let i = 0; i < 3; i++) r += i; return r } return more }
function anyCat(x: any, y: any): any { let r = x; for (let i = 0; i < 3; i++) r = r + y; return r }
function less(a: string, b: string): number { let n = 0; for (let i = 0; i < 3; i++) { if (a < b) n++; if (a >= b) n += 10; if (b <= "m") n += 100 } return n }
function anyLess(a: any, b: any): number { let n = 0; for (let i = 0; i < 3; i++) { if (a < b) n++; if (a >= b) n += 10 } return n }
function numAsStr(s: string): unknown { let r = s; for (let i = 0; i < 2; i++) r = r + 1; return r }
const out: unknown[] = []
for (let k = 0; k < 6; k++) {
  out.push(mixed("a", [1, 2, 3]), mixed("", [0.5, -1]), mixed("x", ["p", 4]), mixed(7 as unknown as string, [1]))
  const l = new Log(); field(l, 1); out.push(field(l, "z"), field(new Log(), 2.5))
  out.push(closure("c")(), closure(9 as unknown as string)())
  out.push(anyCat(1, 2), anyCat(1.5, 2), anyCat("s", 2), anyCat(2, "t"), anyCat(1, 2))
  out.push(less("a", "b"), less("b", "a"), less("q", "q"), less(1 as unknown as string, "2"), less("10" as unknown as string, 9 as unknown as string))
  out.push(anyLess(1, 2), anyLess(2.5, 1), anyLess("a", "b"), anyLess("b", 1), anyLess(undefined, 1), anyLess(3, 4))
  out.push(numAsStr("n"), numAsStr(5 as unknown as string), numAsStr(0.5 as unknown as string))
}
print(out.join(" "))
