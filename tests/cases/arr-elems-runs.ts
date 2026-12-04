// @jit: lit16, lit4, head3
// Consecutive constant-index reads of one array into consecutive registers (an array literal of
// `s[0]` .. `s[15]`, the SDK's `new Mat4(float32Array)`) are one instruction (`GetElems`,
// `expr::get_elem_imm`): an array without holes or a typed array that has them all is read at once,
// anything else element after element as each read would be. What a program computes is JS's: a
// dense array, an ordinary one (holes that the prototype fills or not, past its end, `-0`, NaN,
// objects), typed arrays of every element type, a string, an array-like whose elements are getters
// (run in order, once each; one that throws midway, the ones before it run), a proxy, compiled and
// interpreted; the literal of numbers made dense where it is stored (`m: f64[]`).
function lit16(s: ArrayLike<number>): f64[] {
  const m: f64[] = [s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8], s[9], s[10], s[11], s[12], s[13], s[14], s[15]];
  return m;
}
function lit4(s: any): any[] {
  return [s[0], s[1], s[2], s[3]];
}
function head3(s: any): any[] {
  const a = s[5], b = s[6], c = s[7];
  return [a, b, c];
}
const show = (a: any[]) => a.map((x) => (Object.is(x, -0) ? "-0" : typeof x === "object" && x !== null ? "{" + Object.keys(x).join() + "}" : String(x))).join(",");

const d: f64[] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
let sum = 0;
for (let i = 0; i < 200; i++) sum += lit16(d)[15] + lit4(d)[3] + head3(d)[2];
print(sum, show(lit16(d)), show(lit4(d)), show(head3(d)));
for (const C of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array]) {
  const t = new C(16);
  for (let i = 0; i < 16; i++) t[i] = (i - 3) * 77.25;
  print(C.name, show(lit16(t)), show(lit4(t)), show(head3(t)));
}
const nan = new Float32Array([NaN, -0, Infinity, -1e-45]);
print(show(lit4(nan)), show(lit4(new Float64Array([-0, NaN, 1e308, 5e-324]))));
print(show(lit4([{ a: 1 }, null, undefined, "x"])), show(head3([0, 1, 2, 3, 4, { b: 2 }, [1, 2], -0])));
const holes = [1, , 3, , 5];
print(show(lit4(holes)), show(head3(holes)));
(Array.prototype as any)[3] = "proto";
print(show(lit4(holes)), show(lit4([1, 2])));
delete (Array.prototype as any)[3];
print(show(lit4([1, 2])), show(head3([])), show(head3("abcdefgh")), show(lit4("ab")));
const log: number[] = [];
const like: any = { length: 8 };
for (let i = 0; i < 8; i++) Object.defineProperty(like, i, { get() { log.push(i); return i * 2; } });
print(show(lit4(like)), show(head3(like)), log.join(","));
log.length = 0;
const bad: any = { length: 4, 0: 0, 1: 1, 3: 3 };
Object.defineProperty(bad, 2, { get() { log.push(2); throw new Error("at 2"); } });
try { lit4(bad); } catch (e) { print((e as Error).message, log.join(",")); }
const trap: string[] = [];
const p = new Proxy([5, 6, 7, 8], { get(t, k) { trap.push(String(k)); return (t as any)[k]; } });
print(show(lit4(p)), trap.join(","));
try { lit4(undefined); } catch (e) { print((e as Error).constructor.name); }
try { lit4(null); } catch (e) { print((e as Error).constructor.name); }
// A frozen array, and an array that grows between calls.
print(show(lit4(Object.freeze([9, 8, 7, 6]))));
const grow: any[] = [1];
for (let i = 0; i < 6; i++) { grow.push(i * 10); print(show(lit4(grow))); }
