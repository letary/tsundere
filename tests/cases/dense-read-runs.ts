// @jit: det, sum8, tail4
// Consecutive constant-index reads of one array into consecutive inferred locals are one
// instruction (`GetNumsF`, `convert.rs`): a dense `f64[]` array that has them all is read at once,
// anything else element after element as each read would be. What a program computes is JS's: a
// dense array, an ordinary one (holes, past its end, `-0`, NaN), a typed array, an array-like whose
// elements are getters (run in order, once each; one that throws midway, the ones before it run),
// compiled and interpreted.
function det(a: f64[]): f64 {
  const a00 = a[0], a01 = a[1], a02 = a[2], a03 = a[3];
  return a00 * a03 - a01 * a02;
}
function sum8(a: f64[]): f64 {
  const x0 = a[0], x1 = a[1], x2 = a[2], x3 = a[3], x4 = a[4], x5 = a[5], x6 = a[6], x7 = a[7];
  return x0 + x1 + x2 + x3 + x4 + x5 + x6 + x7;
}
function tail4(a: f64[]): f64 {
  const y0 = a[12], y1 = a[13], y2 = a[14], y3 = a[15];
  return y0 - y1 + y2 * y3;
}

const d: f64[] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
let s = 0;
for (let i = 0; i < 200; i++) s += det(d) + sum8(d) + tail4(d);
print(s, det(d), sum8(d), tail4(d));
const plain = [1, 2, 3];
plain[6] = 7;
print(det(plain as f64[]), sum8(plain as f64[]), tail4(plain as f64[]));
print(det([2, -0, 0, 3] as f64[]), Object.is(det([-0, 0, 0, 1] as f64[]), -0), sum8([NaN, 1, 2, 3, 4, 5, 6, 7] as f64[]));
print(det([1, 2] as f64[]), sum8([] as f64[]), tail4(new Array(16).fill(2) as f64[]));
const f32 = new Float32Array([1.5, 2.5, 3.5, 4.5, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
print(det(f32 as any), sum8(f32 as any), tail4(f32 as any));
const log: number[] = [];
const like: any = { length: 8 };
for (let i = 0; i < 8; i++) Object.defineProperty(like, i, { get() { log.push(i); return i * 2; } });
print(sum8(like), log.join(","));
log.length = 0;
const bad: any = { length: 4 };
for (let i = 0; i < 4; i++) Object.defineProperty(bad, i, { get() { log.push(i); if (i === 2) throw new Error("at " + i); return i; } });
try { det(bad); } catch (e) { print((e as Error).message, log.join(",")); }
// A dense array made shorter, then longer again.
const g: f64[] = [3, 1, 4, 1, 5, 9, 2, 6];
print(sum8(g));
g.length = 5;
print(sum8(g), det(g));
g.push(2, 6, 5);
print(sum8(g), det(g));
