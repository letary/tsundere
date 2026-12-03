// @jit: build
// The generic instructions compiled code runs inline next to typed code, and their slow paths: +,
// -, *, / of int32s that overflow or make -0, of doubles, strings and objects whose valueOf runs;
// comparisons with NaN, strings and objects; == and === of every kind of value; typeof; array
// literals made from typed and untyped values, made dense, with a collection forced between
// allocations where the engine has `gc`. Most of these functions are untyped: the default JIT leaves
// them to the interpreter, the `jit-all` executors run them compiled.
function arith(xs: any[], k: i32): string {
  const out: any[] = [];
  for (let i: i32 = 0; i < xs.length; i++) {
    const x = xs[i];
    out.push(x + k, x - k, x * k, x / k, -x, x + 2147483647, x * -0, x - -1);
  }
  return out.map((v) => (Object.is(v, -0) ? "-0" : String(v))).join(",");
}
let seen = 0;
const vo = { valueOf: () => ++seen };
print(arith([1, 2.5, -2147483648, "s", vo, null, undefined, true, 0], 2), seen);
print(arith([2147483647, -0, NaN], 0));
function compare(xs: any[], y: any): string {
  let s = "";
  for (let i: i32 = 0; i < xs.length; i++) {
    const x = xs[i];
    s += (x < y ? "l" : "-") + (x <= y ? "L" : "-") + (x > 1 ? "g" : "-") + (x >= 1.5 ? "G" : "-") + (!(x < y) ? "n" : "-") + " ";
  }
  return s;
}
print(compare([0, 1, 1.5, 2, NaN, "1", "b", vo, null, undefined], 1.5), compare(["a", "c", 3], "b"), seen);
function equalities(xs: any[]): string {
  let s = "";
  const o = {};
  for (let i: i32 = 0; i < xs.length; i++) {
    const x = xs[i];
    s += [x == 1, x === 1, x != null, x == "1", x === o, x == o, typeof x, x !== undefined, x == 0].map((b) => (b === true ? "T" : b === false ? "F" : b)).join("") + " ";
  }
  return s;
}
print(equalities([1, 1.0, "1", true, null, undefined, 0, -0, "", {}, [1], NaN, { valueOf: () => 1 }, Symbol.iterator]));
function build(n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    const a: f64[] = [i, i * 0.5, i + 0.25, 1];
    const b = [i, "x", a, null];
    if (typeof (globalThis as any).gc === "function") (globalThis as any).gc();
    const c: f64[] = [b[0] as number, a[1], a[2]];
    s += a[0] + a[1] + a[2] + a[3] + c[0] + c[1] + c[2] + (b[2] as f64[]).length;
  }
  return s;
}
print(build(50));
function kinds(n: i32): string {
  const r: string[] = [];
  let t: f64 = 0;
  for (let i = 0; i < n; i++) {
    t = t + 1.5;
    const vals: any[] = [i, i + 0.5, "s" + i, null, [i], { i }, () => i, undefined, i % 2 === 0];
    r.push(vals.map((v) => typeof v).join(""));
  }
  return r.join("|") + t;
}
print(kinds(2));
