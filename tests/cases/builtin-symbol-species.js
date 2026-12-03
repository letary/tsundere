// The well-known symbols nothing consults are there (Symbol.species, isConcatSpreadable,
// unscopables), the constructors' [Symbol.species] getters, the symbols as constant properties,
// Symbol.prototype.description as a getter.
for (const C of [Array, Map, Set, RegExp, ArrayBuffer]) {
  const d = Object.getOwnPropertyDescriptor(C, Symbol.species);
  console.log(C.name, C[Symbol.species] === C, d.get.name, d.set, d.enumerable, d.configurable);
}
class A extends Array {}
console.log(A[Symbol.species] === A, typeof Symbol.isConcatSpreadable, String(Symbol.unscopables), Symbol.species.description);
const sd = Object.getOwnPropertyDescriptor(Symbol, "iterator");
console.log(sd.writable, sd.enumerable, sd.configurable);
const dd = Object.getOwnPropertyDescriptor(Symbol.prototype, "description");
console.log(dd.get.call(Symbol("x")), dd.get.call(Symbol()), Symbol("y").description, typeof dd.set);
try { dd.get.call({}) } catch (e) { console.log(e.name) }
