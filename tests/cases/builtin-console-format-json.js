// `console.log`'s `%j` is JSON.stringify of its argument (`undefined` when there is none,
// `[Circular]` for a cycle, any other error thrown on); `%o` and `%O` print a number, a boolean,
// undefined, null, a symbol and a BigInt as node's inspector does.
console.log("%j|%j|%j|%j", { a: [1, "x"], b: null }, "s", 1.5, [undefined, () => 1]);
console.log("%j and %j", undefined, () => 1);
console.log("%j", { toJSON: () => ({ t: true }) });
const c = { name: "c" };
c.self = c;
console.log("cycle: %j, then %s", c, "on");
try {
  console.log("%j", 1n);
} catch (e) {
  console.log(e.name);
}
console.log("%o %O %o %O %o", 42, -0, true, null, undefined);
console.log("%o|%O|%o", 3.25, Symbol("k"), 10n);
console.log("%j", "only");
console.log("%j %j", 1);
