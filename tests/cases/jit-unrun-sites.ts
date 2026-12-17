// @jit: pick
// A property read on a path a function's first calls never took: compiled after those calls
// (`plan::warm`), it is the VM's read alone (`vmj::get_prop_unrun`), and once the site has run
// and holds a form of its cache, each read counts toward compiling the function again with the
// form inline (the JIT's `left`). The reads stay right throughout: an own slot, a method up the
// chain, a getter, a site that sees several shapes, a receiver that is no object, a read that
// throws; and the function compiled again, more than once, until it no longer is.
class Pt {
  x = 1;
  y = 2;
  get sum(): number {
    return this.x + this.y;
  }
  scale(k: number): number {
    return this.x * k;
  }
}
const shapes: any[] = [{ a: 1, x: 5 }, { b: 2, x: 6 }, { c: 3, x: 7 }, { d: 4, x: 8 }];
function pick(kind: i32, o: any, i: i32): f64 {
  let s: f64 = f64(i) * 0.5;
  if (kind === 1) s += f64(o.x) + f64(o.y);
  else if (kind === 2) s += f64(o.scale(2)) + f64(o.sum);
  else if (kind === 3) s += f64(shapes[i & 3].x);
  else if (kind === 4) s += String(o.length).length;
  else if (kind === 5) {
    try {
      s += f64(o.missing.deeper);
    } catch (e) {
      s += 100;
    }
  }
  return s;
}
const p = new Pt();
let total = 0;
for (let i: i32 = 0; i < 80; i++) total += pick(0, p, i);
print("warm", total);
for (const kind of [1, 2, 3, 4, 5, 1, 2]) {
  let t = 0;
  for (let i: i32 = 0; i < 400; i++) t += pick(kind, kind === 4 ? "abc" : p, i);
  print(kind, t);
}
p.x = 10;
Object.defineProperty(Pt.prototype, "sum", { get() { return -1; } });
let t = 0;
for (let i: i32 = 0; i < 50; i++) t += pick(2, p, i);
print("changed", t);
