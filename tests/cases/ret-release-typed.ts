// @engine: the engine counts references, so a WeakRef's target is gone the moment its last strong reference is (a register of a frame that returned, released), where a collector keeps it until it runs
// What a return releases in a function with typed locals (interp/calls.rs, `ret`; the bound is
// the verifier's, `verify::release_ends`): every register that may hold a heap value the frame
// owns, so an object the frame alone held is gone once it returned: an argument, a local, a
// call's result; arguments past the parameters (a call raises the bound over them,
// `calls::extra_args`), an accessor's argument in a function of no parameter, an object kept in
// a register above the typed locals, the new target `new` leaves in its window (a bound
// function's construction, a raise before any constructor runs). What an earlier frame left in a
// register past the bound is that frame's: gone when it returns.
type f64 = number;
interface V {
  v: f64;
}
class Obj {
  v: f64 = 0;
  constructor(v: f64) {
    this.v = v;
  }
}

// An object parameter of a typed function, its locals numbers.
function weigh(o: V, x: f64): f64 {
  const a: f64 = x * 2;
  const b: f64 = a + 1;
  const c: f64 = b * 0.5;
  return c + o.v;
}
function passOne(): WeakRef<Obj> {
  const o = new Obj(1);
  const r = new WeakRef(o);
  let s: f64 = 0;
  for (let k = 0; k < 3; k++) s += weigh(o, k);
  print("weigh", s, r.deref() !== undefined);
  return r;
}
print("after passOne", passOne().deref());

// An object made in a typed function and kept in a register above its numbers.
let made: WeakRef<Obj> | undefined;
function late(x: f64): f64 {
  const a: f64 = x + 1;
  const b: f64 = a * 2;
  const o = new Obj(b);
  made = new WeakRef(o);
  return o.v + a;
}
print("late", late(3), made!.deref() === undefined);

// Arguments past the parameters, in a function whose registers past them are numbers: gone
// when the call returns, as the parameters are. `made` keeps a WeakRef to the object it makes.
let last: WeakRef<Obj> | undefined;
function mk(k: f64): Obj {
  const o = new Obj(k);
  last = new WeakRef(o);
  return o;
}
function onlyOne(x: any): any {
  if (f64(x) > 100) {
    const a: f64 = f64(x) * 3;
    const b: f64 = a - 1;
    const c: f64 = b * b;
    return c;
  }
  return 1;
}
function callWithMore(): string {
  const f: any = onlyOne;
  const out: string[] = [];
  for (let k = 0; k < 3; k++) {
    const r = f(k, 0, mk(k));
    const dead = last!.deref() === undefined;
    out.push(r + ":" + dead);
  }
  return out.join(" ");
}
print("extra", callWithMore());

// A setter of no parameter: its argument arrives in R1 all the same, and its return releases it
// (the stats build checks that nothing is left).
let sink: f64 = 0;
const holder: any = {};
Object.defineProperty(holder, "x", {
  set: function () {
    if (sink > 100) {
      const a: f64 = 1.5;
      sink = a * a;
    }
    sink += 1;
  },
});
function setIt(): void {
  for (let k = 0; k < 3; k++) holder.x = mk(k);
}
setIt();
print("setter", sink, last!.deref() === undefined);

// A dead temporary of a caller in the registers of the typed function it calls: gone when the
// caller returns.
let temp: WeakRef<Obj> | undefined;
function numbers(x: f64): f64 {
  const a: f64 = x + 1;
  const b: f64 = a * 2;
  const c: f64 = b - 3;
  const d: f64 = c * 4;
  return d;
}
function caller(): f64 {
  temp = new WeakRef(new Obj(5));
  return numbers(1) + numbers(2);
}
print("temp", caller(), temp!.deref() === undefined);

// Many calls: what each released is gone, what is kept stays.
const kept: Obj[] = [];
const refs: WeakRef<Obj>[] = [];
function each(o: V, k: f64): f64 {
  const a: f64 = k * 2;
  const b: f64 = a + o.v;
  return b;
}
function loop(): f64 {
  let s: f64 = 0;
  for (let k = 0; k < 100; k++) {
    const o = new Obj(k);
    refs.push(new WeakRef(o));
    if (k % 10 === 0) kept.push(o);
    s += each(o, k);
  }
  return s;
}
print("loop", loop(), refs.filter((r) => r.deref() !== undefined).length, kept.length);

// `new` of a bound class and of something that is no constructor, in functions whose other
// registers are numbers: the new target the call leaves in its window is released with the frame
// (the stats build checks that nothing is left).
class Made {
  v: f64 = 1
}
const BoundMade: any = Made.bind(null)
let boundRef: WeakRef<any> | undefined
function viaBound(k: f64): f64 {
  const a: f64 = k * 2
  const o = new BoundMade()
  boundRef = new WeakRef(o)
  const b: f64 = a + f64(o.v)
  return b
}
let notCtor: any = () => 1
function failing(k: f64): f64 {
  const a: f64 = k + 1
  try {
    new notCtor()
  } catch (e) {
    return a + 100
  }
  return a
}
let sumB: f64 = 0
for (let k = 0; k < 3; k++) sumB += viaBound(k) + failing(k)
print("new", sumB, boundRef!.deref() === undefined)
