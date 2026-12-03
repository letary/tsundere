// @engine: the string methods ask only an object argument for its [Symbol.split] & co. (the spec
// since ES2025); V8 (node 24) still asks a primitive's prototype, and calls these.
for (const [proto, sym] of [[Number.prototype, Symbol.split], [String.prototype, Symbol.replace], [Boolean.prototype, Symbol.match], [String.prototype, Symbol.search], [Number.prototype, Symbol.matchAll]]) {
  Object.defineProperty(proto, sym, { get() { throw new Error("asked"); }, configurable: true });
}
print("a1b".split(1).join("|"), "aXb".replace("X", "-"), "true".match(true)[0], "abc".search("c"), [..."1x1".matchAll(1)].length);
print("a,b".split({ [Symbol.split]: (s) => "custom " + s }));
