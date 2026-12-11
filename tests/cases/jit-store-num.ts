// A typed value written to a typed field with nothing guarded in the value is a property's write
// (`SetProp`), which its site caches as a typed field's store (`SetPropNum`). Compiled code
// stores it through its field group's proof, as it stores a `SetFieldF`: a number it holds as
// one with no test, a number in the frame after a test; an object that is not the instance, or
// that left its layout, is the interpreter's to write. Every line is what node prints.
// @jit: put, putInt, mixed, fromFrame
class P { x: f64 = 0; y: f64 = 0; n: i32 = 0; constructor(x: number, y: number, n: number) { this.x = x; this.y = y; this.n = n } }
function put(p: P, a: f64, k: i32): void { p.x = a; p.y = k; }
function putInt(p: P, k: i32): void { p.n = k; }
function mixed(p: P, a: f64): f64 { const b: f64 = p.x * 0.5 + a; p.x = b; p.y = b + p.n; return p.x + p.y }
function fromFrame(p: P, v: any, k: any): void { p.x = v; p.n = k; }
const p = new P(1, 2, 3)
let s = 0
for (let i = 0; i < 200; i++) { put(p, i * 0.5, i); s += p.x + p.y; putInt(p, i * 3 - 20); s += p.n; s += mixed(p, i) }
console.log(s, p.x, p.y, p.n)
// The doubles a store keeps as they are.
for (const v of [-0, NaN, Infinity, -Infinity, 1e21, -1.9, 5e-324]) { put(p, v, 7); console.log(Object.is(p.x, v), 1 / p.x, p.y) }
// A value in the frame: an int32 and a double.
for (let i = 0; i < 200; i++) fromFrame(p, i % 2 ? i : i + 0.25, i)
console.log(p.x, p.n)
for (const v of [5, 5.75, -0, 2147483647, -2147483648]) { fromFrame(p, v, v | 0); console.log(p.x, p.n, 1 / p.x) }
// An object that is not the instance, one that left its layout, and one with setters.
const q = new P(1, 2, 3)
;(q as any).extra = 1
const plain: any = { x: "a", y: "b", n: "c" }
let seen: number[] = []
const setter: any = { set x(v: number) { seen.push(v) }, set y(v: number) { seen.push(-v) }, n: 0 }
for (let i = 0; i < 200; i++) { put(q, i + 0.5, i); put(plain, i + 0.5, i); put(setter, i, i); putInt(q, i); putInt(plain, i); put(p, i, i) }
console.log(q.x, q.y, q.n, plain.x, plain.y, plain.n, seen.length, seen[398], seen[399], p.x, p.y)
Object.freeze(p)
try { put(p, 1, 2); console.log("no error") } catch (e) { console.log((e as Error).constructor.name) }
console.log(p.x, p.y)
