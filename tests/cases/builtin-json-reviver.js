// JSON.parse with a reviver: the members are revived first, bottom up and in order, each replaced
// by what the reviver returns; then the reviver is called on the value itself, the top one with
// the key "" and `this` the holder {"": value}. The third argument is the context of "JSON.parse
// source text access": { source } with the text of a primitive the reviver has not replaced, {}
// for an object or array or a replaced value. A reviver that is not callable is ignored. (One that
// returns undefined for a member deletes it: builtin-json-reviver-delete.js.)
const show = (v) => JSON.stringify(v);
const log = [];
const r = JSON.parse('{"a": [1, "s", {"b": null}], "c": true, "d": -0.50}', function (k, v, ctx) {
  log.push(show(k) + "=" + show(v) + " " + show(ctx) + (k === "" ? " top:" + show(Object.keys(this)) : ""));
  return v;
});
print(log.join("\n"));
print(show(r));
// replacing values
const doubled = JSON.parse("[1, [2, 3], {\"x\": 4}]", (k, v) => (typeof v === "number" ? v * 2 : v));
print(show(doubled));
const tagged = JSON.parse('{"n": 1.50, "s": "x\\n", "z": 1e2}', (k, v, ctx) => (k === "" ? v : ctx.source));
print(show(tagged));
print(JSON.parse("5", (k, v) => v + 1), JSON.parse('"s"', (k, v, c) => c.source + "!"), show(JSON.parse("[]", (k, v) => [k])));
print(JSON.parse("{}", function (k, v) {
  return this[""] === v;
}), show(JSON.parse("[1]", (k, v) => (k === "" ? { wrapped: v } : v))));
// a replaced value loses its source; one replaced by the same value keeps it
const seen = [];
JSON.parse('{"a": 1, "b": 2, "c": 3}', function (k, v, ctx) {
  if (k === "a") {
    this.b = 20;
    this.c = 3;
  }
  seen.push(k + ":" + v + ":" + ctx.source);
  return v;
});
print(seen.join(" "));
// a member replaced by an object: its members are revived with no record
const fresh = [];
JSON.parse('{"a": 1, "b": {"c": 2}}', function (k, v, ctx) {
  if (k === "a") this.b = { d: [5] };
  fresh.push(k + ":" + show(ctx));
  return v;
});
print(fresh.join(" "));
// a repeated name: its last value and source
print(show(JSON.parse('{"a": 1, "a": 22}', (k, v, c) => (k === "a" ? c.source : v))));
// the array is revived by index up to its length at that moment
const grown = JSON.parse("[1, 2]", function (k, v) {
  if (k === "0") this.push(3);
  return v;
});
print(show(grown));
// not callable: ignored
print(show(JSON.parse("[1]", 5)), show(JSON.parse("[1]", {})), show(JSON.parse("[1]", null)));
// an exception from the reviver propagates
try {
  JSON.parse('[1, 2, 3]', (k, v) => {
    if (v === 2) throw new RangeError("no twos");
    return v;
  });
} catch (e) {
  print(e.name, e.message);
}
