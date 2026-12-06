// `Math.f(x)` of the realm's `Math` is one instruction (`MathF`) when the function is the realm's
// and the arguments are numbers, and the call as written otherwise; a constant of `Math` and
// arithmetic of constants are the number. Every line is what node prints.
function f(a: any, b: any) { return [Math.abs(a), Math.max(a, b), Math.min(a, b), Math.hypot(a, b), Math.round(a), Math.sign(b), Math.pow(a, b), Math.atan2(a, b), Math.floor(a), Math.max(a, b, 1), Math.abs()].join() }
console.log(f(-2.5, 3)); console.log(f("-2.5", { valueOf() { return 3 } })); console.log(f(-0, 0)); console.log(f(NaN, undefined))
const real = Math.max
Math.max = (a: number, b: number) => a + b
console.log(f(1, 2)); Math.max = real; console.log(f(1, 2))
;(Math as any).extra = 1; console.log(f(1, 2))
function g(x: number) { try { return Math.sqrt(x) + Math.abs(x) } finally { } }
function* gen(x: number) { yield Math.abs(x); yield Math.max(x, yield 0) }
console.log(g(16), [...gen(-3)].join(), ((x: number) => Math.floor(x))(2.5))
class K { v = Math.abs(-4); m(d = Math.max(1, 2)) { return d + this.v } }
console.log(new K().m(), Math.abs.call(null, -1))
// Constants: folded where the text allows it (`Math.PI * 2 * x`, not `x * Math.PI * 2`).
function turn(x: number) { return Math.PI * 2 * x }
function deg(x: f64): f64 { return x * (Math.PI / 180) }
function mixed(x: number) { return x < Math.PI ? -Math.PI : Math.SQRT2 + (1 << 4) }
console.log(turn(1), deg(180), mixed(1), mixed(4), 7 % 3 * 2, -0 * 1, 1 / (0 * -1), Math.E, Math.LN2 + Math.LN10, [Math.SQRT1_2, Math.LOG2E, Math.LOG10E].join())
// Many calls: what the JIT compiles, and a function replaced while the loop runs.
function sum(n: number) { let s = 0; for (let i = 0; i < n; i++) s += Math.abs(i - 100.5) + Math.max(i, 50) + Math.floor(i / 3) + Math.sqrt(i) + Math.hypot(i, 4) + Math.sign(i - 7) + Math.round(i * 0.3); return s }
console.log(sum(3000))
const floor = Math.floor
Math.floor = (x: number) => floor(x) + 1
console.log(sum(3000))
Math.floor = floor
console.log(sum(3000), delete (Math as any).extra, sum(10))
