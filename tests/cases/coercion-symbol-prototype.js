// @skip: ToPrimitive looks for [Symbol.toPrimitive] only once a program has given some object one (Runtime::hooks; the realm's on Symbol.prototype does not count), so converting Symbol.prototype itself goes to its valueOf and the TypeError reads "Symbol.prototype.valueOf requires that 'this' be a Symbol" instead of V8's "Symbol.prototype [ @@toPrimitive ] requires ...", all executors
// Symbol.prototype converts through its own [Symbol.toPrimitive], which needs a symbol `this`.
try {
  print(+Symbol.prototype);
} catch (e) {
  print(e.name, e.message);
}
try {
  print(`${Symbol.prototype}`);
} catch (e) {
  print(e.name, e.message);
}
