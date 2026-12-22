// @jit: first reads Map.get
// What a call site tells the JIT of the builtins the interpreter called there before its function
// was compiled (`CallH`'s mark; docs/jit.md, "Reads of a map"): a site that only read a map is
// compiled reading it; one that called builtins of two kinds, or another native after the
// builtin, or the builtin as a plain function, is the call as written, with the same answers.
const m = new Map<number, number>([[1, 10], [2, 20], [3, 30]]);
const s = new Set<number>([1, 3]);
const arr = [5, 6, 7];

function first(k: i32, n: i32): f64 {
  let t: f64 = 0;
  for (let i: i32 = 0; i < n; i++) t += m.get(k) ?? -1;
  return t;
}

// One site, receivers of several kinds: the map's `get`, the set's `has`, an array's `at`.
function mixed(o: any, name: string, k: i32, n: i32): string {
  let last: any;
  for (let i: i32 = 0; i < n; i++) last = o[name](k);
  return String(last);
}

// `get` taken off the prototype and called with no receiver: a TypeError, each time.
const bare = Map.prototype.get;
function plain(k: i32, n: i32): string {
  let r = "";
  for (let i: i32 = 0; i < n; i++) {
    try {
      r = String((bare as any)(k));
    } catch (e) {
      r = (e as Error).constructor.name;
    }
  }
  return r;
}

for (let r = 0; r < 6; r++) {
  print(first(1 + (r % 4), 40));
  print(mixed(m, "get", 2, 30), mixed(s, "has", 3, 30), mixed(arr, "at", 1, 30), mixed(m, "has", 9, 30), mixed(m, "get", 3, 30));
  print(plain(1, 20));
}
// The site of `first` after its map's `get` is replaced, and put back.
const get = Map.prototype.get;
(Map.prototype as any).get = function (this: Map<number, number>, k: number) {
  return (get.call(this, k) ?? 0) + 1;
};
print(first(2, 40), first(7, 40));
Map.prototype.get = get;
print(first(2, 40), first(7, 40));
