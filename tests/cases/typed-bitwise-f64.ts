// A bitwise operator converts an f64 operand as JS does (ToInt32): `x | 0` of an f64 is an i32,
// the operator's own `i32(x)` (compile/typed.rs). Typed and inferred operands of every kind of
// double: NaN, the infinities, -0, fractions, values past 2^31 and 2^32.

function bits(x: f64, y: f64): string {
  const a = x | 0
  const b = ~x
  const c = x >> 1
  const d = x >>> 0
  const e = x & y
  const f = x ^ 0xff
  const g = (x * 3) << 2
  let h: i32 = 0
  h |= x
  return [a, b, c, d, e, f, g, h].join(" ")
}

for (const x of [0, -0, 1.5, -1.5, 2.7, -2.7, 2147483647.5, 2147483648, -2147483649, 4294967301, 1e20, NaN, Infinity, -Infinity]) {
  print(x, bits(f64(x), 12.9))
}
