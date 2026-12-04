// @engine: an f64[] / i32[] array is the engine's dense array (dense-strict.ts): a store converts to its kind, a hole is a TypeError
// A typed value written to a dense array by `SetNumF` / `SetNumW`: an f64 into an i32[] converted
// as the array converts what is stored (the assignment's value stays the f64), a write at the length
// appends, past it is the dense array's error, and its message.
function putDenseF(a: f64[], i: number, v: i32): void {
  a[i] = v + 0;
}
function putDenseI(a: i32[], i: number, v: f64) {
  const w: f64 = v / 2;
  const r = (a[i] = w);
  return r;
}
const df: f64[] = [1, 2, 3];
putDenseF(df, 0, 7);
putDenseF(df, 3, 8);
print(df.join(","), df.length);
try {
  putDenseF(df, 9, 1);
} catch (e) {
  print((e as Error).name + ": " + (e as Error).message);
}
const di: i32[] = [1, 2, 3];
print(putDenseI(di, 0, 7), putDenseI(di, 1, -3), putDenseI(di, 3, 1e10), di.join(","), di.length);
try {
  putDenseI(di, 7, 2);
} catch (e) {
  print((e as Error).name + ": " + (e as Error).message);
}
