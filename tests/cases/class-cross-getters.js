// Getters as the builtins and the language's copying forms see them: an object literal's getter
// is an own enumerable property (Object.keys / values / entries, JSON.stringify, for..in, object
// spread, destructuring and Object.assign read it); a class's getter lives on the prototype, not
// enumerable, so only a direct read and destructuring reach it.
let reads = 0;
const lit = {
  a: 1,
  get b() {
    reads++;
    return this.a + 1;
  },
  c: 3,
};
print(Object.keys(lit).join(), Object.values(lit).join(), JSON.stringify(Object.entries(lit)));
print(JSON.stringify(lit), reads);
const seen = [];
for (const k in lit) seen.push(k);
print(seen.join());
const copy = { ...lit, d: 4 };
print(JSON.stringify(copy), lit.propertyIsEnumerable("b"), copy.propertyIsEnumerable("d"));
const { b, ...others } = lit;
print(b, JSON.stringify(others), reads);
const target = Object.assign({}, lit);
print(target.b, reads);

class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  get len() {
    return Math.hypot(this.x, this.y);
  }
  get [`${"di"}m`]() {
    return 2;
  }
}
const p = new Point(3, 4);
print(Object.keys(p).join(), JSON.stringify(p), JSON.stringify({ ...p }));
const keys = [];
for (const k in p) keys.push(k);
print(keys.join(), p.len, p.dim, "len" in p, Object.hasOwn(p, "len"));
const { len, dim, x } = p;
print(len, dim, x);

// A setter in a literal is not run by spread or Object.assign onto a new object (they define on
// the copy, or set on a target without one).
let sets = 0;
const withSetter = {
  set v(n) {
    sets++;
  },
  w: 1,
};
print(JSON.stringify({ ...withSetter }), sets);
const t2 = { set w(n) { sets += 10; } };
Object.assign(t2, withSetter);
print(sets);
