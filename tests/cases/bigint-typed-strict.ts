// @engine: what goes around TypeScript differs from a browser here by design: a dense array (`f64[]`, `i32[]`) and a struct class's number field convert what is stored as a Float64Array element does, so a BigInt there is ToNumber's TypeError (node stores it); a method's typed parameter is a gate at its entry, which throws ToNumber's TypeError where node's text throws the one of mixing; making an array dense turns a BigInt element into NaN (0 for i32), as a symbol's, since the conversion runs no code.
// @jit: store, storeW, field
class V implements Struct {
  x: f64;
  n: i32;
  constructor(x: any, n: any) {
    this.x = x;
    this.n = n;
  }
}
const op = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
function store(a: f64[], i: i32, v: any): f64 {
  a[i] = v;
  return a[i];
}
function storeW(a: i32[], i: i32, v: any): i32 {
  a[i] = v;
  return i32(a[i]);
}
function field(p: V, v: any): f64 {
  p.x = v;
  return p.x;
}
const fs: f64[] = [1, 2, 3];
const ws: i32[] = [1, 2, 3];
const p = new V(1, 2);
let acc = 0;
for (let k = 0; k < 2000; k++) acc += store(fs, 0, k) + storeW(ws, 1, k) + field(p, k);
print(acc);
for (const v of [5, "6", 7n, -(2n ** 70n), Object(8n), { valueOf: () => 9n }]) {
  print(op(() => store(fs, 1, v)), op(() => storeW(ws, 2, v)), op(() => field(p, v)), op(() => new V(v, 1).x), op(() => new V(1, v).n), fs.join(), ws.join());
}
class W {
  add(v: f64): f64 {
    return v + 1;
  }
}
const w = new W();
print(op(() => w.add(2)), op(() => w.add(2n as any)), op(() => w.add("3" as any)));
// Made dense: a BigInt element becomes NaN (0 for i32), as a symbol does.
const holder: { a: f64[]; b: i32[] } = { a: [], b: [] };
const mixed: any[] = [1, 2n, 3, Symbol("s")];
holder.a = mixed;
const mixedW: any[] = [1, 2n, 3];
holder.b = mixedW;
print(holder.a.join(), holder.b.join(), mixed === holder.a);
