// @jit: lookups reads Map.get, sumAt reads Map.get, live reads Map.get, counted reads Map.has, members reads Set.has, viaBody inlines lookupOne, viaBody reads Map.get
// Calls of `Map.prototype.get`, `has` and `Set.prototype.has` whose sites called the realm's
// builtin, read in compiled code from the receiver's table (docs/jit.md, "Reads of a map"): keys
// of every kind (int32s and doubles in machine registers, NaN, -0, strings made at run time,
// objects, symbols, BigInts), a missing key, no argument, more than one; results held after the
// map let go of them; the map changed between the reads; the call's register holding the last
// count of what it held before, with an uncounted register reading it. Then what such a site meets
// once compiled:
// a subclass with and without its own `get`, a map with an own `get`, `Map.prototype.get`
// replaced and put back, a receiver that is no map (an object that borrowed the method, a
// proxy of a map, a set), `call`, a frozen map, a map whose prototype changed; a site inside a
// callee compiled into its caller.
const show = (v: any): string => (typeof v === "symbol" ? v.toString() : typeof v === "bigint" ? v + "n" : String(v));
const tryIt = (f: () => any): string => {
  try {
    return show(f());
  } catch (e) {
    return (e as Error).constructor.name;
  }
};
const obj = {};
const sym = Symbol("s");
const m = new Map<any, any>([
  [1, "one"],
  [2.5, "two.5"],
  [NaN, "nan"],
  [0, "zero"],
  ["", "empty"],
  ["ab", "ab"],
  [obj, "obj"],
  [sym, "sym"],
  [true, "true"],
  [null, "null"],
  [undefined, "undef"],
  [10n, "big"],
]);
const keys: any[] = [1, 1.0, 0.5 * 2, 2.5, NaN, 0 / 0, -0, 0, "", "ab", "a" + "b", "b", obj, {}, sym, Symbol("s"), true, false, null, undefined, 10n, 5n * 2n, "1"];

function lookups(map: Map<any, any>, ks: any[]): string {
  let out = "";
  let n: f64 = 0;
  for (let i: i32 = 0; i < ks.length; i++) {
    out += show(map.get(ks[i])) + " ";
    n += 1;
  }
  return out + n;
}
for (let r = 0; r < 6; r++) print(r, lookups(m, keys));

// Number keys in machine registers: an int32 and a double, found and missing.
const nums = new Map<number, number>();
for (let i = 0; i < 64; i++) nums.set(i * 0.5, i);
function sumAt(map: Map<number, number>, n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const a = map.get(i);
    const b = map.get(i * 0.5 + 0.25);
    const c = map.get(i * 0.5);
    s += (a === undefined ? -1 : a) + (b === undefined ? 1000 : b) + (c === undefined ? -7 : c);
  }
  return s;
}
for (let r = 0; r < 6; r++) print("sum", r, sumAt(nums, 40 + r));

// `has` of a map and of a set, no argument, and a key of each kind.
function counted(map: Map<any, any>, ks: any[]): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i < ks.length; i++) if (map.has(ks[i])) c += 1 << (i % 20);
  return c + (map.has() ? 1000000000 : 0);
}
const set = new Set<any>([1, "ab", NaN, -0, obj, sym, undefined]);
function members(s: Set<any>, ks: any[]): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i < ks.length; i++) if (s.has(ks[i])) c += 1 << (i % 20);
  return c;
}
function noKey(map: Map<any, any>): string {
  let out = "";
  for (let i: i32 = 0; i < 3; i++) out += show(map.get()) + "," + show(map.get(1, "more", 2)) + ",";
  return out;
}
for (let r = 0; r < 6; r++) print("has", r, counted(m, keys), members(set, keys), noKey(m), noKey(new Map([[undefined, "u"]])));

// Results that hold the last count of what they read, and a map changed between the reads: every
// value is a fresh object the map gives up right after it was read.
class Box {
  v: f64 = 0;
  constructor(v: f64) {
    this.v = v;
  }
}
function churn(map: Map<number, Box>, n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const k: i32 = i & 7;
    if (map.get(k) !== undefined) s += 1;
    map.set(k, new Box(i));
    const b = map.get(k);
    map.delete(k);
    if (b !== undefined) s += b.v;
    s += map.get(k) === undefined ? 0.5 : 100;
    map.set(k, new Box(-i));
  }
  return s;
}
const boxes = new Map<number, Box>();
for (let r = 0; r < 6; r++) print("churn", r, churn(boxes, 30 + r), boxes.size);
const held: Box[] = [];
function keep(map: Map<number, Box>, n: i32): i32 {
  for (let i: i32 = 0; i < n; i++) {
    const b = map.get(i);
    if (b !== undefined) held.push(b);
  }
  map.clear();
  return held.length;
}
for (let r = 0; r < 4; r++) {
  const fresh = new Map<number, Box>();
  for (let i = 0; i < 10; i++) fresh.set(i, new Box(i + r));
  print("kept", r, keep(fresh, 12), held[held.length - 1].v, fresh.size);
}

// What the call's register held before the read (the result of the call made there before) is
// the last count of a value: given back through the VM, with what an uncounted register holds of
// it kept first (`b` read after the read, in `live`).
const make = (v: f64) => new Box(v);
const two = new Map<number, Box>([[0, new Box(-1)]]);
function dead(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const b = make(i);
    s += b.v;
    const c = two.get(i & 1);
    if (c !== undefined) s += c.v;
  }
  return s;
}
function live(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const b = make(i);
    const c = two.get(i & 1);
    if (c !== undefined) s += c.v;
    s += b.v;
  }
  return s;
}
for (let r = 0; r < 6; r++) print("last", r, dead(5 + r), live(5 + r));

// What a compiled site meets next.
let calls = 0;
class Plain extends Map<any, any> {}
class Own extends Map<any, any> {
  get(k: any) {
    calls++;
    return "own " + super.get(k);
  }
}
const plain = new Plain([[1, "plain"], ["ab", "plain ab"]]);
const own = new Own([[1, "sub"]]);
const shadow = new Map<any, any>([[1, "shadowed"]]);
(shadow as any).get = (k: any) => "own property " + show(k);
const borrowed = { get: Map.prototype.get } as unknown as Map<any, any>;
const proxied = new Proxy(m, {});
const frozen = Object.freeze(new Map<any, any>([[1, "frozen"], [NaN, "frozen nan"]]));
const orphan = new Map<any, any>([[1, "orphan"]]);
Object.setPrototypeOf(orphan, { get: Map.prototype.get, has: Map.prototype.has });
const few = [1, "ab", NaN];
print("plain", lookups(plain, few), calls);
print("own", lookups(own, few), calls);
print("shadow", lookups(shadow, few));
print("borrowed", tryIt(() => lookups(borrowed, few)));
print("proxied", tryIt(() => lookups(proxied, few)), tryIt(() => counted(proxied, few)));
print("a set", tryIt(() => lookups(set as any, few)), tryIt(() => members(m as any, few)));
print("frozen", lookups(frozen, few), counted(frozen, few));
print("orphan", lookups(orphan, few), counted(orphan, few));
print("call", Map.prototype.get.call(m, 1), tryIt(() => Map.prototype.get.call({}, 1)), Set.prototype.has.call(set, "ab"));
const orig = Map.prototype.get;
Map.prototype.get = function (this: Map<any, any>, k: any) {
  return "replaced " + show(k) + " " + (this === m);
};
print("replaced", lookups(m, few), noKey(m));
Map.prototype.get = orig;
print("put back", lookups(m, few), sumAt(nums, 3));
for (let r = 0; r < 4; r++) print("again", r, lookups(r % 2 ? plain : m, few), sumAt(nums, 10));

// A site in a callee compiled into its caller.
function lookupOne(map: Map<any, any>, k: any) {
  return map.get(k);
}
function viaBody(map: Map<any, any>, n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const v = lookupOne(map, i & 3);
    s += typeof v === "number" ? v : 0.25;
  }
  return s;
}
const small = new Map<any, any>([[0, 1], [1, 10], [2, 100]]);
for (let r = 0; r < 8; r++) print("body", r, viaBody(small, 20 + r));
print("body", viaBody(new Own([[1, 5]]), 8), calls, tryIt(() => viaBody(borrowed, 4)));
