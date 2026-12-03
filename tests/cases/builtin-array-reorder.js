// reverse, fill, copyWithin: in place, returning `this`. fill and copyWithin take relative
// positions (from the end when negative, clamped); copyWithin copies as if through a temporary,
// so overlapping ranges move correctly in either direction.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const inf = 1 / 0;
// reverse
const r = [1, 2, 3, 4, 5];
print(show(r.reverse()), r.reverse() === r, show(r), show([].reverse()), show([1].reverse()), show([1, 2].reverse()), show([1, 2, 3, 4].reverse()));
const objs = [{ k: "a" }, { k: "b" }];
objs.reverse();
print(objs[0].k, objs[1].k);
const like = { length: 3, 0: "a", 1: "b", 2: "c", reverse: [].reverse, fill: [].fill, copyWithin: [].copyWithin };
like.reverse();
print(like[0], like[1], like[2], like.length);
// fill
function fl(args) {
  const a = [1, 2, 3, 4, 5];
  if (args.length === 0) a.fill();
  else if (args.length === 1) a.fill(args[0]);
  else if (args.length === 2) a.fill(args[0], args[1]);
  else a.fill(args[0], args[1], args[2]);
  return show(a);
}
print(fl([]), fl([0]), fl([0, 2]), fl([0, -2]), fl([0, 1, 3]), fl([0, 1, -1]), fl([0, -3, -1]), fl([0, 3, 1]));
print(fl([9, 0 / 0, 0 / 0]), fl([9, -inf, inf]), fl([9, 10]), fl([9, "1", "2"]), fl([9, 1, undefined]), fl([9, undefined, 2]));
const shared = {};
const filled = [1, 2, 3].fill(shared);
print(filled[0] === shared, filled[2] === shared, [1].fill(2) === [1], show({ length: 2, fill: [].fill }.fill("z")));
like.fill("f", 1);
print(like[0], like[1], like[2]);
// copyWithin
function cw(args) {
  const a = [1, 2, 3, 4, 5];
  if (args.length === 0) a.copyWithin();
  else if (args.length === 1) a.copyWithin(args[0]);
  else if (args.length === 2) a.copyWithin(args[0], args[1]);
  else a.copyWithin(args[0], args[1], args[2]);
  return show(a);
}
print(cw([]), cw([0]), cw([1]), cw([0, 3]), cw([1, 0]), cw([0, 1]), cw([-2, -3, -1]), cw([0, 1, 2]), cw([2, 0, 3]));
print(cw([3, 0]), cw([0, 3, 4]), cw([1, 3, 2]), cw([10, 0]), cw([0, 10]), cw([-inf, inf]), cw([0 / 0, 2]), cw([1, 0, -1]));
const cl = { length: 4, 0: "a", 1: "b", 2: "c", 3: "d", copyWithin: [].copyWithin };
cl.copyWithin(0, 2);
print(cl[0], cl[1], cl[2], cl[3]);
// `this` undefined
const fns = [[].reverse, [].fill, [].copyWithin];
for (let i = 0; i < fns.length; i++) {
  const f = fns[i];
  print(check(() => f(0)));
}
print([].reverse.length, [].fill.length, [].copyWithin.length);
