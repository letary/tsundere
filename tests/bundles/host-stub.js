const __stub = new Proxy(function () {}, {
  get: (t, k) => (k === Symbol.toPrimitive ? () => 0 : k === Symbol.iterator ? function* () {} : k === "then" ? undefined : k === "length" ? 0 : __stub),
  set: () => true,
  has: () => true,
  apply: () => __stub,
});
for (const n of ["_creatorTree", "_creatorDevice", "_creator", "_creatorFetch", "_creatorStorage", "_creatorApp", "_creatorUI", "_creatorUtils"]) globalThis[n] = __stub;
globalThis.setLoop = () => 0;
globalThis.setInterval = () => 0;
globalThis.setTimeout = () => 0;
globalThis.clearInterval = () => {};
globalThis.clearTimeout = () => {};
