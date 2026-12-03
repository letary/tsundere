// console.log of a symbol prints `Symbol(description)` (also for %s); %d, %i and %f print NaN
// for one instead of throwing as a conversion would. print() writes String() of each argument.
const s = Symbol("tag");
console.log(s, Symbol(), Symbol.iterator, Symbol.for("reg"));
console.log("%s|%s", s, Symbol(""), "rest");
console.log("%d %i %f", Symbol("n"), Symbol(), Symbol("f"));
console.log("before", s, "after");
console.log(s, "%s", "not a format");
console.info(Symbol("info"));
print(s, Symbol(), "with text", Symbol("é😀"));
print(`${String(s)}`, [String(s)].join(), String(Symbol("a")).length);
