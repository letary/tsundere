// Subclasses of the builtin classes: an instance is the subclass's (its prototype, its methods)
// and still the builtin's (its behaviour).
function probe(name, make) {
  try {
    const [o, C, B] = make();
    console.log(name, o instanceof C, o instanceof B, Object.getPrototypeOf(o) === C.prototype, typeof o.extra === "function" ? o.extra() : "no method");
  } catch (e) { console.log(name, "THROWS", e.constructor.name + ": " + e.message); }
}
probe("Error", () => { class E extends Error { constructor(m) { super(m); this.name = "E"; } extra() { return this.message + "!"; } } return [new E("x"), E, Error]; });
probe("TypeError", () => { class E extends TypeError { extra() { return this.message; } } return [new E("t"), E, TypeError]; });
probe("Array", () => { class A extends Array { extra() { return this.length; } } const a = new A(); a.push(1, 2); return [a, A, Array]; });
probe("Map", () => { class M extends Map { extra() { return this.size; } } const m = new M([[1, 2]]); return [m, M, Map]; });
probe("Set", () => { class S extends Set { extra() { return this.size; } } return [new S([1, 2]), S, Set]; });
probe("Promise", () => { class P extends Promise { extra() { return "p"; } } return [new P(() => {}), P, Promise]; });
probe("Object", () => { class O extends Object { extra() { return "o"; } } return [new O(), O, Object]; });
probe("Uint8Array", () => { class U extends Uint8Array { extra() { return this.length; } } return [new U(3), U, Uint8Array]; });
probe("RegExp", () => { class R extends RegExp { extra() { return this.source; } } return [new R("a+"), R, RegExp]; });
probe("Date", () => { class D extends Date { extra() { return typeof this.getTime(); } } return [new D(0), D, Date]; });
probe("Number", () => { class N extends Number { extra() { return this + 1; } } return [new N(4), N, Number]; });
probe("ArrayBuffer", () => { class B extends ArrayBuffer { extra() { return this.byteLength; } } return [new B(8), B, ArrayBuffer]; });
probe("WeakMap", () => { class W extends WeakMap { extra() { return "w"; } } return [new W(), W, WeakMap]; });
const mapped = (() => { class A extends Array {} const a = A.from([1, 2, 3]); return [a instanceof A, A.of(7, 8) instanceof A, A.of(7, 8).length, a.length, Array.isArray(a)]; })();
console.log("Array.from / map", ...mapped);
// A subclass of Array is an array in every way: elements, length, the methods, spreading.
class Stack extends Array {
  peek() { return this[this.length - 1]; }
  get empty() { return this.length === 0; }
}
const s = new Stack();
s.push(1, 2, 3);
s[5] = 9;
console.log(s.peek(), s.length, s.empty, [...s].length, JSON.stringify(s), s.indexOf(3), s.slice(0, 2).length, Array.isArray(s), s instanceof Stack);
s.length = 2;
console.log(s.pop(), s.pop(), s.empty, new Stack(3).length, new Stack(1, 2).peek(), Stack.from("ab").peek());
class Tagged extends Uint8Array { sum() { let t = 0; for (const b of this) t += b; return t; } }
const t = new Tagged([1, 2, 3]);
console.log(t.sum(), t.length, t instanceof Uint8Array, t.subarray(1).length);
