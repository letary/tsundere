// @env: TSUN_HOST=1
// @jit: sums, kinds, alternate, guarded, deep
// Typed host functions (tsun-dev's `host`, TSUN_HOST=1) called from compiled code, which calls
// their fast entries itself on arguments lent above its registers: numbers of each width in
// typed registers, booleans, arguments that are no numbers (the entry's ordinary call), a site
// whose callee changes between host functions, builtins and JS functions, a host function that
// throws into a compiled caller's handler, and one that calls back into compiled code, which
// throws through it, nested deep enough to end in the stack-overflow RangeError. Under node
// (--bless) `host` is a model of the same functions in JS: the expected output.
const host = (globalThis as any).host ?? model();
function model() {
  const what = (v: any) => (typeof v === "symbol" ? "a symbol" : typeof v === "bigint" ? "a BigInt" : null);
  const num = (name: string, v: any, i: number) => {
    if (what(v)) throw new TypeError(`${name}: argument ${i} is ${what(v)}, not a number`);
    return +v;
  };
  return {
    sum4: (id: any, x: any, y: any, z: any) =>
      (num("sum4", id, 1) >>> 0) + Math.fround(num("sum4", x, 2)) + Math.fround(num("sum4", y, 3)) + Math.fround(num("sum4", z, 4)),
    mul: (a: any, b: any) => num("mul", a, 1) * num("mul", b, 2),
    ints: (a: any, b: any, c: any, d: any) => `${num("ints", a, 1) | 0} ${num("ints", b, 2) >>> 0} ${(num("ints", c, 3) << 16) >> 16} ${num("ints", d, 4) & 255}`,
    pick: (c: any, a: any, b: any) => {
      const [x, y] = [num("pick", a, 2), num("pick", b, 3)];
      return c ? x : y;
    },
    not: (b: any) => !b,
    neg: (x: any) => -num("neg", x, 1),
    sqrtModel(x: number) {
      if (x >= 0) return Math.sqrt(x);
      throw new RangeError(`sqrt of ${x}`);
    },
    sqrt: (x: any) => host.sqrtModel(num("sqrt", x, 1)),
    callModel(x: number) {
      return +(globalThis as any).handler(x);
    },
    call: (x: any) => host.callModel(num("call", x, 1)),
  };
}
// Numbers in typed registers: i32, f64, constants.
function sums(n: i32): f64 {
  const f = host.sum4;
  const g = host.mul;
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = f64(i) * 0.25;
    s = s + f64(f(i, x, 1.5, -i)) + f64(g(x, i)) + f64(g(i, -2));
  }
  return s;
}
print(sums(50), sums(0));
// The widths, booleans, and arguments that are no numbers, from one compiled site each.
function kinds(n: i32): string {
  let out = "";
  const vals = [0, -1, 2147483648, 4294967295, 1.9, -0.5, 1e19, NaN, "7", null, true, [3]];
  for (let i: i32 = 0; i < n; i++) {
    const v = vals[i % 12];
    out += host.ints(v, v, v, v) + "|" + host.pick(v, i, -i) + "|" + host.not(v) + ";";
  }
  return out;
}
print(kinds(12));
// One site, the callee changing: host functions, a builtin, a JS function, then host again.
function plus(a: any, b: any) {
  return a + b;
}
function alternate(n: i32): string {
  const fs = [host.mul, host.neg, Math.max, plus, host.not, host.mul];
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    const f = fs[i % 6];
    out += String(f(i, 3)) + ",";
  }
  return out;
}
print(alternate(12));
print(alternate(6));
// Thrown by a host function: a refusal of its ordinary call, its own `Err`, caught here.
function guarded(n: i32): string {
  let out = "";
  for (let i: i32 = -2; i < n; i++) {
    try {
      out += host.sqrt(i * 4) + " ";
      if (i === 1) out += host.mul(Symbol("s") as any, 2);
    } catch (e: any) {
      out += e.name + ":" + e.message + " ";
    }
  }
  return out;
}
print(guarded(3));
// Back into JS from a host function, which throws through it into compiled code.
(globalThis as any).handler = (x: number) => {
  if (x < 0) throw new Error("neg " + x);
  return x * 10;
};
function deep(n: i32): string {
  let out = "";
  for (let i: i32 = -1; i < n; i++) {
    try {
      out += host.call(i) + " ";
    } catch (e: any) {
      out += "caught " + e.message + " ";
    }
  }
  return out;
}
print(deep(3));
(globalThis as any).handler = (x: number): number => deepest(x + 1);
function deepest(x: number): number {
  return host.call(x);
}
try {
  deepest(0);
} catch (e: any) {
  print(e.name);
}
(globalThis as any).handler = (x: number) => x + 0.5;
print(deep(2));
