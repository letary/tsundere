// @error: `e` is declared twice in one scope
// A catch clause's block cannot redeclare the clause's binding (a SyntaxError in JS).
try {
  throw 1;
} catch (e) {
  let e = 2;
  print(e);
}
