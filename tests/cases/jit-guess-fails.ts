// Compiled code leaves where a value is not the instance its declaration says (the proof of a
// group of declared fields); a function that leaves there again and again is compiled again
// with those accesses generic (the JIT's `left`), and gives the same results before, while and
// after: for the declared shape, for an object with the fields elsewhere, for one without them.
class P { x: number = 1; y: number = 2; o: P | null = null }
class Q extends P { z: number = 5 }
function sum(p: P): number { let s = 0; for (let i = 0; i < 4; i++) s += p.x + p.y + (p.o ? 1 : 0); return s }
function put(p: P, v: number): number { p.x = v; p.y = v + 1; return p.x * 10 + p.y }
const good = new P()
const sub = new Q()
const odd = { y: 2, o: null, x: 1 } as unknown as P
const bare = { x: 3 } as unknown as P
const linked = new P(); linked.o = good
function run(n: number, a: P, b: P): number { let s = 0; for (let i = 0; i < n; i++) s += sum(i & 1 ? a : b); return s }
const out: (number | string)[] = []
out.push(run(50, good, good), run(50, good, sub), run(50, good, odd), run(50, odd, linked), run(50, good, good))
out.push(String(run(10, bare, good)))
for (let i = 0; i < 20; i++) out.push(put(i % 3 ? good : (odd as P), i))
out.push(good.x, good.y, odd.x, odd.y, Object.keys(odd).join())
print(out.join(" "))
