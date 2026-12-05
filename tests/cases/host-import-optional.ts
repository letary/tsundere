// @env: TSUN_HOST=1
// Optional host imports: one the host has (`sum4`, declared optional), ones it lacks (`absent`,
// `absent2`: undefined, which the program tests before it calls), tested with `if`, `?.`, `typeof`
// and `??`; a call of a missing one is the TypeError of a call of undefined. Under node (--bless)
// `host:test` is the model tests/host/test.mjs, which exports the missing ones as undefined.
declare module "host:test" {
  const sum4: ((id: u32, x: f32, y: f32, z: f32) => f64) | undefined;
  const absent: ((x: f64) => f64) | undefined;
  const absent2: ((x: f64) => f64) | undefined;
}
import { sum4, absent, absent2 as other } from "host:test";
// V8 names the callee's expression where the engine has its value: "is not a function" alone.
const show = (f: () => unknown): string => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${/is not a function$/.test(e.message) ? "not a function" : e.message}`;
  }
};
print(typeof sum4, typeof absent, typeof other, absent === undefined, other === undefined);
if (sum4) print(sum4(1, 2, 3, 4));
if (absent) print("absent is here");
else print("absent is not");
print(absent?.(1), other?.(2) ?? "none", sum4?.(1, 1, 1, 1));
const pick = (x: number) => (absent ?? ((y: number) => y * 10))(x);
print(pick(4));
print(show(() => (absent as any)(1)), show(() => (other as any)(2)));
// In a typed loop: the test once, the call where it holds.
function loop(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    if (sum4) s = s + sum4(i, 0.5, 0.5, 0.5);
    if (absent) s = s + absent(f64(i));
  }
  return s;
}
print(loop(20), loop(0));
