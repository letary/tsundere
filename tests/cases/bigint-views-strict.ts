// @engine: what goes around TypeScript differs from a browser here by design: consecutive reads of a place declared `f64[]` into inferred locals (`GetNumsF`), a typed array's element read into an `f64` (`const v: f64 = a[i]`) and arithmetic of an `f64` result on one are the gate `+a[i]`, so a BigInt64Array's or a BigUint64Array's element there is ToNumber's TypeError (node's text reads the BigInt and computes with it, or throws the TypeError of mixing); the elements' bits are never read as doubles.
// @jit: det, getF2, getV
function det(a: f64[]): f64 {
  const a00 = a[0], a01 = a[1], a02 = a[2], a03 = a[3];
  return a00 * a03 - a01 * a02;
}
function getF2(a: Float64Array, i: i32): f64 {
  return a[i] * 2;
}
function getV(a: Float64Array, i: i32): f64 {
  const v: f64 = a[i];
  return v;
}
const op = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
const d: f64[] = [1, 2, 3, 4];
const f = new Float64Array([1.5, 2, 3, 4]);
let acc = 0;
for (let k = 0; k < 2000; k++) acc += det(d) + det(f as any) + getF2(f, 1) + getV(f, 2);
print(acc);
// The same bits as doubles would be tiny numbers; as BigInts they are 1, 2, 3, 4.
for (const a of [new BigInt64Array([1n, 2n, 3n, 4n]), new BigUint64Array([1n, 2n, 3n, 4n])] as any[]) {
  print(op(() => det(a)), op(() => getF2(a, 0)), op(() => getV(a, 3)), op(() => getF2(a, 9)), op(() => getV(a, -1)));
}
print(det(d), det(new Float32Array([1, 2, 3, 4]) as any), getF2(f, 0), getV(f, 0));
