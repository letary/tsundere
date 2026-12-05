// @env: TSUN_HOST=1
// @jit: counts, echoes, words
// Signatures declared for host functions of none (tsun-dev's bridge `test`: `loose`, `echo` and
// `word` are untyped): the program links, and each typed call (`CallI`) gives the host's function
// the arguments as the declaration made them, which it converts itself (a `u32` as its value past
// 2^31, not the int32 its register holds), in the interpreter and from compiled code, which calls
// a function of no fast or raw entry through the instruction's handler. A declared `boolean`
// result is held as any value: what the host gives. Under node (--bless) `host:test` is the model
// tests/host/test.mjs, with no declarations: the expected output.
declare module "host:test" {
  function loose(x: f64): f64;
  function echo(x: u32): f64;
  function word(): boolean;
}
import { loose, echo, word } from "host:test";
print("ran", loose(1), loose(2.5));
print(echo(7), echo(2147483647), echo(2147483648), echo(3000000000), echo(4294967295), echo(0));

// Typed loops of typed calls.
function counts(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + loose(f64(i));
  return s;
}
function echoes(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = f64(i) * 1000000000;
    s = s + echo(x);
  }
  return s;
}
function words(n: i32): string {
  let out = "";
  for (let i: i32 = 0; i < n; i++) out = out + word();
  return out;
}
for (let k = 0; k < 3; k++) print(counts(100), echoes(5), words(3), typeof word());
