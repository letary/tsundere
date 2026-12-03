// Locals with no declared type, typed by what flows into them (compile/infer.rs): literals, typed
// arithmetic, typed parameters and calls, gates, `Math` calls, guarded reads of struct fields,
// dense and typed array elements, a branch narrowed by `typeof`, `let x;` assigned later, steps
// and compound assignments; and locals that stay dynamic (a string, an untyped call, a `**`).
// Every value printed is what the untyped text computes.

class P implements Struct {
  x: f64
  y: f64
  n: i32
  constructor(x: number, y: number, n: number) {
    this.x = x
    this.y = y
    this.n = n
  }
}

function twice(v: f64): f64 {
  return v * 2
}

function flows(p: P, q: P, a: f64[], t: Float32Array, k: i32, s: f64) {
  const lit = 3
  const half = 0.5
  const sum = k + s
  const call = twice(s) + lit
  const gate = f64(k)
  const root = Math.sqrt(s * s + 16)
  const big = Math.max(lit, half, k)
  const imul = Math.imul(k, 3)
  const dx = p.x - q.x
  const dy = p.y - q.y
  const len = Math.hypot(dx, dy)
  const cnt = p.n + q.n
  const first = a[0] + a[a.length - 1]
  const tf = t[1] * 2
  const bits = (k << 3) | 1
  const masked = s | 0
  let later
  later = dx * dy
  let acc = 0
  for (let i = 0; i < a.length; i++) acc += a[i] * half
  let mixed = 1
  mixed *= 1.5
  mixed |= 0
  print(lit, half, sum, call, gate, root, big, imul, dx, dy, len, cnt, first, tf, bits, masked, later, acc, mixed)
}

function narrowed(v: number | number[]) {
  const x = typeof v === "number" ? v : v[0]
  const y = "number" === typeof v ? v : 2
  return x * y
}

function stays(o: { s: string }, f: () => number, e: number) {
  const str = o.s
  const r = f()
  let pw = 2
  pw **= e
  const cat = str + 1
  return [str, r, pw, cat].join(",")
}

function seqs(p: P) {
  let a = 1, b = 2
  const c = (a = p.x * 2, b = a + 1, a * b)
  const d = p.y > 0 ? p.y : -p.y
  return [a, b, c, d].join(" ")
}

const p = new P(1.5, -2, 7), q = new P(4, 2.25, -3)
const arr: f64[] = [1, 2.5, 4]
const f32 = new Float32Array([0.5, 1.25, 2])
flows(p, q, arr, f32, 5, 3)
flows(p, q, arr, f32, -2147483648, -0)
print(narrowed(4), narrowed([5, 6]))
print(stays({ s: "ab" }, () => 7, 10))
print(seqs(p), seqs(q))
