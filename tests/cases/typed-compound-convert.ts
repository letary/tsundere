// A compound assignment to a typed variable types as its expanded form: `s += p.x * p.m` is
// accepted wherever `s = s + p.x * p.m` is, its guarded reads converting on a miss.
class P implements Struct {
  x: f64 = 0
  m: f64 = 0
  constructor(x: number, m: number) { this.x = x; this.m = m }
}
type PLike = P | { x: number; m: number }
function sum(ps: P[]): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < ps.length; i++) {
    const p = ps[i]
    s += p.x * p.m
  }
  return s
}
function expanded(ps: P[]): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < ps.length; i++) {
    const p = ps[i]
    s = s + p.x * p.m
  }
  return s
}
// every compound operator on a guarded tree, an element of a dense array and of a typed array
function ops(p: P, xs: f64[], ys: Float64Array): f64 {
  let s: f64 = 100
  s -= p.x
  s *= p.m + xs[0]
  s /= ys[1] * 2
  s %= p.x + 7
  s += Math.sqrt(p.m * 4)
  s += xs[1] - ys[0]
  return s
}
// i32: the bitwise compound operators stay i32 on a converting operand
function bits(p: P, xs: i32[]): i32 {
  let b: i32 = 0xff
  b &= p.x
  b |= xs[0]
  b ^= p.m
  b <<= xs[1]
  b >>= 1
  return b
}
// a captured variable (a cell) and a module slot
let total: f64 = 0
function cells(ps: PLike[]): f64 {
  let acc: f64 = 1
  const bump = () => { acc *= 2 }
  for (let i: i32 = 0; i < ps.length; i++) {
    const p = ps[i] as P
    acc += p.x * p.m
    total += p.m
    bump()
  }
  return acc
}
const ps = [new P(1, 2), new P(3, 4), new P(-1.5, 0.25)]
print(sum(ps), expanded(ps))
// misses: plain objects with the same names, numbers in strings
const plain: any[] = [{ x: 1, m: 2 }, { x: "3", m: 4 }, new P(5, 6)]
print(sum(plain), expanded(plain))
print(ops(new P(3, 5), [1, 2], new Float64Array([0.5, 4])), ops({ x: 3, m: 5 } as any, [1, 2], new Float64Array([0.5, 4])))
print(bits(new P(0x3c, 0x11), [0x100, 3]), bits({ x: 0x3c, m: "17" } as any, [0x100, 3]))
print(cells(ps), cells(plain), total)
