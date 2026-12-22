// @jit: drive inlines onMove
// @jit: drive removes onMove
// @jit: writes removes onMove
// @jit: catches removes onMove
// @jit: nested removes onMove
// @jit: wide removes onMove
// Instances a caller makes for the callees compiled into it (docs/jit.md, "Objects made for a
// body"): an event made at a site whose handlers only read and write its fields is no cell, and
// is made where compiled code hands the callee's frame to the interpreter (a guess that failed,
// an exception, the fuel) or calls a function it did not compile in. Then handlers that let it
// go (stored, returned, passed on, captured, compared, watched), which keep it made, classes
// whose `new` is a constructor's call, and bodies two deep.
class P {
  x: f64 = 0;
  y: f64 = 0;
  constructor(x: f64, y: f64) {
    this.x = x;
    this.y = y;
  }
}
interface H {
  onMove(p: P): void;
}
let sum: f64 = 0;
let count: i32 = 0;
function drive(h: H, k: f64, moves: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < moves; i++) {
    const x: f64 = k + i * 0.5;
    h.onMove(new P(x, 1));
    s += x;
  }
  return s;
}
const reader: H = { onMove(p: P) { sum += p.x * p.y; count++; } };
for (let r = 0; r < 6; r++) print(drive(reader, r, 20), sum, count);
// Two handlers at the site, then a third it did not compile in, which keeps the event: made
// before that call, with its fields, its class and its own keys.
const scaled: H = { onMove(p: P) { sum -= p.x + p.y; } };
for (let r = 0; r < 6; r++) print(drive(r % 2 ? reader : scaled, r, 10), sum, count);
const kept: P[] = [];
const keeper: H = { onMove(p: P) { kept.push(p); } };
print(drive(keeper, 3, 4), kept.length, kept[0].x, kept[3].x, kept[2].y);
print(kept[0] instanceof P, Object.getPrototypeOf(kept[1]) === P.prototype, kept[0] !== kept[1], Object.keys(kept[2]).join());
kept[1].x = 100;
print(kept[0].x, kept[1].x, JSON.stringify(kept[3]));
for (let r = 0; r < 3; r++) print(drive(reader, r, 10), sum, count);

// A function the site saw and does not compile in (past the instructions a body may have): the
// call as written, the event made for it.
let big: f64 = 0;
const large: H = {
  onMove(p: P) {
    let a: f64 = p.x, b: f64 = p.y;
    for (let k: i32 = 0; k < 3; k++) {
      a = a * 0.5 + b;
      b = b * 0.25 + a;
      if (a > 1000) a -= 1000;
      if (b > 1000) b -= 1000;
    }
    const c: f64 = a * b - p.x * 0.125 + p.y * 0.0625;
    const d: f64 = (c > 100 ? c - 100 : c + 1) * (p.x < 5 ? 0.5 : 0.75);
    big += a + b + d + (p.x > 3 ? 1 : 2) + (p.y < 2 ? 3 : 4);
  },
};
function wide(h1: H, h2: H, k: f64): f64 {
  for (let i: i32 = 0; i < 8; i++) {
    h1.onMove(new P(k + i, 2));
    h2.onMove(new P(k - i, 1));
  }
  return big + sum;
}
for (let r = 0; r < 6; r++) print(wide(reader, large, r), wide(large, reader, r + 1));

// Fields written in the body, then read where the interpreter goes on: a sum that meets a string
// leaves compiled code after the writes, and the event made there holds them.
let acc: any = 0;
let seen: f64 = 0;
const writer: H = {
  onMove(p: P) {
    p.x = p.x * 2;
    p.y = p.y + 1;
    acc = acc + p.x;
    seen += p.x + p.y;
  },
};
function writes(h: H, k: f64, moves: i32): f64 {
  for (let i: i32 = 0; i < moves; i++) h.onMove(new P(k + i, i));
  return seen;
}
for (let r = 0; r < 8; r++) {
  if (r === 5) acc = "s";
  print(writes(writer, r, 6), acc);
}

// A body that throws half-way: the event made where it leaves, the message read from it.
let partial: f64 = 0;
const thrower: H = {
  onMove(p: P) {
    partial += p.x;
    if (p.x > 9) throw new RangeError("far " + p.x + " " + p.y);
    partial += p.y;
  },
};
function catches(h: H, k: f64, moves: i32): string {
  let last = "";
  for (let i: i32 = 0; i < moves; i++) {
    try {
      h.onMove(new P(k + i, 2));
    } catch (e) {
      last = (e as Error).message;
    }
  }
  return last;
}
for (let r = 0; r < 8; r++) print(catches(thrower, r, 6), partial);
// The catch inspects the event it made: kept in a variable, it is made.
function inspects(h: H, k: f64, moves: i32): string {
  let out = "";
  for (let i: i32 = 0; i < moves; i++) {
    const ev = new P(k + i, 3);
    try {
      h.onMove(ev);
    } catch (e) {
      out = (e as Error).message + " / " + ev.x + " " + ev.y;
    }
  }
  return out;
}
for (let r = 0; r < 6; r++) print(inspects(thrower, r + 4, 4), partial);

// Handlers that let the event go: each keeps it made.
let stored: P | null = null;
const fns: (() => f64)[] = [];
function take(p: P): f64 { return p.x - p.y; }
let taken: f64 = 0;
let same: i32 = 0;
const probe = new P(0, 0);
const refs: WeakRef<P>[] = [];
const storer: H = { onMove(p: P) { stored = p; } };
const passer: H = { onMove(p: P) { taken += take(p); } };
const capturer: H = { onMove(p: P) { fns.push(() => p.x + p.y); } };
const comparer: H = { onMove(p: P) { if (p === probe || Object.is(p, probe)) same--; if (p === p) same++; } };
const watcher: H = { onMove(p: P) { refs.push(new WeakRef(p)); } };
interface R { onMove(p: P): P }
const returner: R = { onMove(p: P) { return p; } };
function lets(h: H, k: f64): void {
  for (let i: i32 = 0; i < 5; i++) h.onMove(new P(k + i, k));
}
function gives(h: R, k: f64): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < 5; i++) s += h.onMove(new P(k + i, k)).x;
  return s;
}
for (let r = 0; r < 4; r++) {
  lets(storer, r);
  lets(passer, r);
  lets(capturer, r);
  lets(comparer, r);
  lets(watcher, r);
  print(stored!.x, stored!.y, taken, fns.length, fns[fns.length - 1](), same, refs.length, gives(returner, r));
}

// `new` that calls its constructor: one with side effects, a subclass.
let built: i32 = 0;
class Counted {
  x: f64 = 0;
  constructor(x: f64) {
    this.x = x;
    built++;
  }
}
class Sub extends P {
  z: f64 = 5;
}
interface HC { onMove(c: Counted): void }
interface HS { onMove(s: Sub): void }
const countedReader: HC = { onMove(c: Counted) { sum += c.x; } };
const subReader: HS = { onMove(s: Sub) { sum += s.x + s.y + s.z; } };
function counts(h: HC, hs: HS, k: f64): f64 {
  for (let i: i32 = 0; i < 5; i++) {
    h.onMove(new Counted(k + i));
    hs.onMove(new Sub(k, i));
  }
  return sum;
}
for (let r = 0; r < 6; r++) print(counts(countedReader, subReader, r), built);

// Bodies two deep: a handler that makes an event for another it calls, and one that passes its
// own on (kept made: it lets it go).
let deep: f64 = 0;
const inner: H = { onMove(p: P) { deep += p.x * 3 - p.y; } };
const outer: H = { onMove(p: P) { inner.onMove(new P(p.y + 1, p.x)); } };
const relay: H = { onMove(p: P) { inner.onMove(p); deep += p.y; } };
function nested(h: H, k: f64): f64 {
  for (let i: i32 = 0; i < 6; i++) h.onMove(new P(k + i, i * 2));
  return deep;
}
for (let r = 0; r < 6; r++) print(nested(outer, r), nested(relay, r));
print(sum, count, seen, partial, deep);
