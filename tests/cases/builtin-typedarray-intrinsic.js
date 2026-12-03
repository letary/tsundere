// %TypedArray%: the typed arrays' constructors' parent (no global names it), with from, of and
// [Symbol.species]; the methods it shares with Array.prototype check their receiver.
const TA = Object.getPrototypeOf(Int8Array);
console.log(typeof TA, TA.name, TA.length, TA.prototype === Object.getPrototypeOf(Int8Array.prototype), TA.prototype.constructor === TA);
console.log(Object.getPrototypeOf(TA) === Function.prototype, Int8Array.hasOwnProperty("from"), TA.hasOwnProperty("from"), Int8Array.from([1, 2]).join(), Float32Array.of(1.5).join());
for (const f of [() => TA(), () => new TA(), () => TA.from([1]), () => TA.of(1)]) { try { f(); console.log("no error"); } catch (e) { console.log(e.name, e.message); } }
console.log(TA[Symbol.species] === TA, Uint8Array[Symbol.species] === Uint8Array, typeof TypedArray, Object.getOwnPropertyNames(globalThis).includes("%TypedArray%"));
console.log(Object.getOwnPropertyNames(TA).sort().join(), Int8Array.BYTES_PER_ELEMENT);
const proto = Object.getPrototypeOf(Int8Array.prototype);
for (const name of ["at", "every", "join", "includes", "indexOf", "keys", "values", "entries", "reverse", "forEach", "find"]) {
  try { proto[name].call([1, 2], () => true); console.log(name, "no error"); } catch (e) { console.log(name, e.name); }
}
let called = false;
try { proto.every.call({ length: 1, 0: 1 }, () => (called = true)); } catch (e) { console.log(e.name, called); }
const iter = {};
Object.defineProperty(iter, Symbol.iterator, { get() { throw new RangeError("source first"); } });
try { TA.from(iter); } catch (e) { console.log(e.name, e.message); }
console.log(new Int16Array([5, 6]).at(-1), [...new Uint8Array([1, 2]).entries()].join("|"), proto[Symbol.iterator] === proto.values);
