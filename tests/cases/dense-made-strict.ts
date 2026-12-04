// @engine: an f64[] field is a dense array (dense-strict.ts): what a constructor stores into one is converted, and a literal made dense where it is made is the same array the store makes dense; strictness is introduced nowhere else
// Where a literal is made dense at its creation (`fresh.rs`), and where it is not, seen from inside
// the callee before anything else could make it dense: a literal passed to a parameter declared
// `f64[]` stays the caller's ordinary array (the parameter is a prediction), and so does one passed
// to a parameter declared `number[]`, to a method, to a callee the module assigns or a local
// shadows. A constructor that stores its parameter into its `f64[]` field gets it dense only when
// the store comes first on the path its constant flag chooses: one that writes the parameter
// first, reads `arguments`, or is given a flag that is no constant or false sees an ordinary array
// (its hole made 0 by the store).
function strict(a: f64[]): string {
  try {
    a[5] = 1;
    return "ordinary " + a.length;
  } catch (e) {
    return (e as Error).message;
  }
}
function loose(a: number[]): string {
  a[5] = 1;
  return "ordinary " + a.length;
}
print("declared f64[]:", strict([1, 2, 3]));
print("number[]:", loose([1, 2, 3]));
const o = { strict };
print("a method:", o.strict([1, 2, 3]));
let assigned = (a: f64[]): string => strict(a.slice(0, 0).concat(a) as f64[]);
assigned = (a: f64[]): string => {
  a[5] = 1;
  return "ordinary " + a.length;
};
print("assigned callee:", assigned([1, 2, 3]));
{
  const strict = (a: number[]) => {
    a[5] = 1;
    return "ordinary " + a.length;
  };
  print("shadowed:", strict([1, 2, 3]));
}
function convert(a: f64[]): string {
  (a as any)[0] = "7";
  return typeof a[0] + " " + a[0];
}
print("converted:", convert([1, 2, 3]), convert([1, "2" as any, 3]));

class M implements Struct {
  m: f64[];
  constructor(src: number[], own?: boolean) {
    if (own) { this.m = src as f64[]; return; }
    src[4] = 9;
    this.m = src as f64[];
  }
}
class A implements Struct {
  m: f64[];
  constructor(src: number[]) {
    arguments[0][4] = 9;
    this.m = src as f64[];
  }
}
const yes = Math.random() < 2, no = !yes;
print("stored first:", new M([1, 2, 3], true).m.join(","), new M([1, 2, 3], yes).m.join(","));
print("written first:", new M([1, 2, 3], no).m.join(","), new M([1, 2, 3], false).m.join(","), new M([1, 2, 3]).m.join(","));
print("arguments:", new A([1, 2, 3]).m.join(","));
// A literal made dense at the call holds what the store would have made of it: a hole 0, a value
// that is no number NaN; the field's array then grows by appending, and a hole is its error.
const odd = new M([1, , "x" as any, {} as any, 2.5], true).m;
print("converted at the call:", odd.join(","), odd.length);
odd.push(7);
print("grown:", odd.join(","), odd.length);
try {
  odd[10] = 1;
} catch (e) {
  print("hole:", (e as Error).message);
}
