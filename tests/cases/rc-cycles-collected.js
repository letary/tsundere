// Cycles: an object referring to itself and a two-object ring. The output is right everywhere;
// only the stats executor sees the cells that stay allocated.
let a = { self: null, v: 1 };
a.self = a;
let p = { other: null, v: 2 };
let q = { other: p, v: 3 };
p.other = q;
print(a.self.self.v, p.other.other.v, q.other.v);
a = null;
p = null;
q = null;
