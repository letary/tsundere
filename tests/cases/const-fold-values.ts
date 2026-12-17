// A module's constant of a number is read as the number where its declaration has run
// (compile/scope.rs, "The temporal dead zone"): in a comparison, a `case`, arithmetic with a
// constant form, a shift, a mask, an index, an array literal, a test, a plain read. What must not
// change is the value: -0, fractions, int32's edges and past them, large integers, the types an
// annotation gives (`f64` keeps a double, `i32` an int32), and what the slot holds for whoever
// reads it later.
const A = 2, B = -3, C = (7), P = +5, NEG = -(-4);
const D: f64 = 4, E: i32 = -5, F: f64 = 0.25;
const H = 0.5, Z = -0, ZERO = 0, NZ: f64 = -0;
const MAX = 2147483647, MIN = -2147483648, PAST = 2147483648, BELOW = -2147483649;
const BIG = 9007199254740993, TINY = 5e-324, HUGE = 1e308;
const S = "s", T = true;

function show(x: unknown): string {
  return Object.is(x, -0) ? "-0" : String(x);
}

function compares(x: number): string {
  const out: string[] = [];
  out.push(String(x === A), String(x !== B), String(x < C), String(x <= P), String(x > NEG), String(x >= D));
  out.push(String(x === E), String(x === F), String(x === H), String(x === Z), String(x === NZ), String(x == ZERO));
  out.push(String(x === MAX), String(x === MIN), String(x === PAST), String(x === BELOW), String(x === BIG), String(x === TINY));
  out.push(String(A < x), String(MAX > x), String(PAST <= x));
  return out.join(" ");
}
for (const x of [2, -3, 7, 4, -5, 0.25, 0.5, 0, -0, 2147483647, -2147483648, 2147483648, -2147483649, 9007199254740992, 5e-324, NaN, Infinity]) {
  console.log(show(x), compares(x));
}

function arith(x: number): string {
  return [x + A, x - B, x * C, x / D, x % P, A - x, D * x, x + F, x * H, x - Z, x + NZ, x * ZERO, x + MAX, x - MIN, x * PAST, x / BELOW, x + BIG, x * TINY, x * HUGE].map(show).join(" ");
}
console.log(arith(3));
console.log(arith(-0));
console.log(arith(0.5));
console.log(arith(2147483647));

function bits(x: number): string {
  return [x << A, x >> A, x >>> A, x & C, x | P, x ^ NEG, x << MAX, x >> PAST, x & MIN, x | BELOW, x >>> ZERO, ~x & E, x | 0].map(show).join(" ");
}
console.log(bits(13));
console.log(bits(-13));
console.log(bits(2147483647));

function typedArith(i: i32, f: f64): string {
  const a = i + A;
  const b: f64 = f * D;
  const c: i32 = i32(i * C);
  const d = f + F;
  const e: f64 = A;
  const g: i32 = E;
  const h = i < MAX ? i + 1 : i;
  let s: f64 = 0;
  for (let k: i32 = 0; k < C; k++) s += k * H;
  for (let k = 0; k < P; k += 1) s += k;
  return [a, b, c, d, e, g, h, s, i === A, f === D, f === F, i !== E, f > NZ].map(show).join(" ");
}
console.log(typedArith(2, 4));
console.log(typedArith(-5, 0.25));
console.log(typedArith(2147483646, -0));

function indexes(): string {
  const xs = [10, 11, 12, 13, 14, 15, 16, 17];
  const f = new Float64Array([0.5, 1.5, 2.5, 3.5, 4.5]);
  const words = [A, B, C, D, E, F, H, Z, MAX, PAST, BIG];
  return [xs[A], xs[C], xs[ZERO], xs[P], f[A], f[ZERO], words.map(show).join(",")].join(" ");
}
console.log(indexes());

function tests(): string {
  const out: string[] = [];
  if (A) out.push("A");
  if (ZERO) out.push("ZERO");
  if (Z) out.push("Z");
  if (!Z) out.push("!Z");
  if (NZ) out.push("NZ");
  if (H && A) out.push("H&&A");
  out.push(ZERO ? "y" : "n", A ? "y" : "n", String(!A), String(!!H), String(void A));
  return out.join(" ");
}
console.log(tests());

function plain(): unknown[] {
  return [A, B, C, P, NEG, D, E, F, H, Z, ZERO, NZ, MAX, MIN, PAST, BELOW, BIG, TINY, HUGE, S, T];
}
console.log(plain().map(show).join(" "));
console.log(typeof D, typeof Z, typeof A, Object.is(D, 4), Object.is(NZ, -0), Object.is(Z, -0), 1 / Z, 1 / NZ);

// The module's own code, after the declarations.
console.log(A === 2, B < 0, C * 2, D / 2, E | 0, F * 4, show(Z), MAX + 1, MIN - 1, PAST | 0, BELOW >>> 0);
const arrow = (x: number) => x === A || x === D || x === PAST;
console.log(arrow(2), arrow(4), arrow(2147483648), arrow(3));
class K {
  static s = A + D;
  v = C * F;
  m(x: number): boolean {
    return x === E;
  }
}
console.log(K.s, new K().v, new K().m(-5), new K().m(5));
