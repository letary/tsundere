// @engine: a function that runs before the declaration of a module's constant it reads gets what the slot holds then (docs/language.md, "Where it differs"): 0 for one typed by its declaration or inferred, `undefined` for one that is not; node throws a ReferenceError. Folding a constant's reads must not change that: they are folded in a function only when nothing can run before the declaration (compile/scope.rs, "The temporal dead zone").
// Everything before `LATE` is inert (functions, a class, literals), so `LATE` is folded in `early`
// and `late`; `run()` is a call, so the constants after it are not, and `before()` reads the slots.
const LATE = 2;
function late(): number {
  return LATE + 1;
}
class Holder {
  static v = 1;
  get late(): number {
    return LATE * 2;
  }
}
const arrow = (k: number) => k === LATE;
function before(): unknown[] {
  return [AFTER, TYPED, FLOAT, HALF, STR, AFTER === 3, TYPED + 1];
}
function run(): string {
  try {
    return before().map(String).join(" ");
  } catch (e) {
    return (e as Error).name;
  }
}
console.log(late(), new Holder().late, arrow(2), Holder.v);
console.log(run());
const AFTER = 3;
const TYPED: i32 = 4;
const FLOAT: f64 = 5;
const HALF = 0.5;
const STR = "s";
console.log(run());
// A class whose static initialiser reads a name runs code at its definition: what follows it is
// not folded in functions.
class Reads {
  static v = typeof Holder;
}
const AFTER_CLASS = 6;
function afterClass(): number {
  return AFTER_CLASS;
}
console.log(Reads.v, afterClass());
