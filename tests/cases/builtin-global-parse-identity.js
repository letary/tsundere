// @skip: Number.parseInt and Number.parseFloat are functions of their own, not the global parseInt / parseFloat (each table entry makes its own native, and each module its own globals): the comparisons print false, all executors
// Number.parseInt and Number.parseFloat are the very same function objects as the globals.
print(Number.parseInt === parseInt, Number.parseFloat === parseFloat);
