// shift, splice that removes more than it inserts, and reverse with a missing index delete
// properties of an array-like.
const o = { length: 3, 0: "a", 1: "b", 2: "c", shift: [].shift, splice: [].splice, reverse: [].reverse };
print(o.shift(), o.length, o[0], o[1], o[2]);
const p = { length: 3, 0: "a", 1: "b", 2: "c", splice: [].splice };
print(JSON.stringify(p.splice(0, 2)), p.length, p[0], p[2]);
const q = { length: 3, 0: "a", reverse: [].reverse };
q.reverse();
print(q[0], q[2]);
