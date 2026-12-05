// @env: TSUN_HOST=1
// @engine: a result that breaks its declared type is a TypeError; node has no declarations
// @jit: ints, nums
// A typed call (`CallI`) of a host function of no signature, which the link takes for any
// declaration (tsun-dev's bridge `test`: `echo` gives back its first argument, `word` a string):
// the result is checked against the declared type at run time, in the interpreter and from
// compiled code (every executor, the fuel's every third pass too). A number where one is due
// goes on (an `i32` result that is a double of an int32 is that int32); anything else is a
// TypeError the program catches, and no typed register holds it.
declare module "host:test" {
  function echo(x: f64): i32;
  function word(): f64;
}
import { echo, word } from "host:test";
const a: i32 = echo(2);
print(a, echo(-3), echo(2147483647));
for (const x of [1.5, 2147483648, NaN, -Infinity]) {
  try {
    print(echo(f64(x)));
  } catch (e) {
    print(e.name, e.message);
  }
}
try {
  const w: f64 = word();
  print("no error", w);
} catch (e) {
  print(e.name, e.message);
}

// The same from typed loops: the throw leaves the loop at the call; the sum before it stands.
function ints(n: i32, bad: i32): string {
  let s: i32 = 0;
  try {
    for (let i: i32 = 0; i < n; i++) {
      let x: f64 = f64(i);
      if (i === bad) x = 0.5;
      s = i32(s + echo(x));
    }
    return "sum " + s;
  } catch (e) {
    return "caught at sum " + s + ": " + e.message;
  }
}
function nums(n: i32, bad: i32): string {
  let s: f64 = 0;
  try {
    for (let i: i32 = 0; i < n; i++) {
      if (i === bad) s = s + word();
      else s = s + f64(echo(f64(i)));
    }
    return "sum " + s;
  } catch (e) {
    return "caught at sum " + s + ": " + e.message;
  }
}
for (let k = 0; k < 3; k++) print(ints(10, -1), "|", ints(10, 7), "|", nums(10, -1), "|", nums(10, 4));
