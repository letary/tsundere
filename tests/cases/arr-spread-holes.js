// An array literal with both a spread and holes: a hole before the first spread, between
// spreads, after the last element and at the end (a trailing elision sets `length`).
const show = (a) => print(a.length, JSON.stringify(a), Object.keys(a).join(","), a.map((x) => typeof x).join(","));
const xs = [1, 2];
show([, ...xs]);
show([0, , ...xs]);
show([...xs, , 3]);
show([...xs, ,]);
show([...xs, , ,]);
show([, ...xs, , ...xs, , 9, ,]);
show([...[], , ...""]);
show([...xs, , ..."ab", , ...new Set([7])]);
// the holes read as undefined, `in` says they are none, iteration gives undefined
const h = [...xs, , 4];
print(h[2], 2 in h, [...h].length, [...h][2], h.indexOf(undefined), h.includes(undefined));
// evaluation order: every element in source order, the holes between
const log = [];
const e = (v) => (log.push(v), v);
const o = [e("a"), , ...[e("b")], , e("c")];
print(log.join(""), o.length, Object.keys(o).join(","));
