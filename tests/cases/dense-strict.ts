// @engine: a dense array converts what is stored into it and has no holes (docs/language.md, "Dense arrays"): the deviations from JS a program that breaks its annotation meets
// The rules of dense arrays where a program does what the annotation forbids: every store from
// any code converts (`+x` for f64, `x | 0` for i32), a hole is a TypeError that names the index and
// the length, `new Array(n)` under the annotation is n zeros, an ordinary array stored into an
// annotated place is converted in place (its holes 0, every holder sees the same array), and
// freezing takes the array out of its kind.
const a: f64[] = [1, 2, 3];
const ia: i32[] = [1, 2, 3];
const any_: any = a;
const anyi: any = ia;
// Converting stores, from untyped code and the builtins.
any_[0] = "4.5";
anyi[0] = 7.9;
any_.push("8", { valueOf() { return 9; } }, undefined);
anyi.push(-1.5, "12", null, true);
Array.prototype.unshift.call(any_, "0.25");
any_.fill("2", 6, 7);
any_.splice(1, 0, "6", false);
Reflect.set(anyi, 1, "3.7");
Object.defineProperty(any_, 2, { value: "11" });
print(JSON.stringify(a), JSON.stringify(ia));
// Every hole-maker is a TypeError.
for (const f of [() => (any_[20] = 1), () => delete any_[0], () => (any_.length = 30), () => (anyi[anyi.length + 1] = 0), () => Object.defineProperty(any_, 40, { value: 1, writable: true, enumerable: true, configurable: true })]) {
  try {
    f();
    print("no error");
  } catch (e) {
    print(e.constructor.name, e.message);
  }
}
// What does not make a hole: a write at the length, a shorter length, pop, shift.
any_[a.length] = 5;
any_.length = 4;
print(a.pop(), a.shift(), JSON.stringify(a), a.length);
// Zeros, not holes, in an annotated `new Array(n)`.
const z: f64[] = new Array(3);
const zi: i32[] = Array(2);
const filled: f64[] = new Array(2).fill(1.5);
print(JSON.stringify(z), JSON.stringify(zi), JSON.stringify(filled), 0 in z, z[2] + 1);
// An ordinary array stored into an annotated place: converted in place, one array for all.
const raw: any[] = [1, "2", , null, true, "x", { a: 1 }];
let r: f64[] = [];
r = raw;
print(r === raw, JSON.stringify(raw), raw.length, 2 in raw);
const ri: any = [1.9, -2.5, "7"];
const k: i32[] = ri;
print(JSON.stringify(ri), k === ri);
class Holder {
  v: f64[];
  constructor(x: any) {
    this.v = x;
  }
}
const src = ["5", 6];
new Holder(src);
print(JSON.stringify(src));
// Another kind, a closed array: left as they are.
const keep: any = Object.freeze([1, "2"]);
const kf: f64[] = keep;
const other: i32[] = a as any;
print(JSON.stringify(kf), JSON.stringify(other), Object.isFrozen(kf));
// Freezing takes an array out of its kind: from then on it is an ordinary frozen array.
const fz: f64[] = [1, 2];
Object.freeze(fz);
try {
  (fz as any)[0] = "x";
} catch (e) {
  print(e.constructor.name, e.message);
}
print(JSON.stringify(fz), Object.isFrozen(fz));
const sealed: f64[] = [3, 4];
Object.seal(sealed);
(sealed as any)[0] = "5";
print(JSON.stringify(sealed));
