// @error: `x` is declared twice in one scope
// A `let` / `const` is declared once per scope (a SyntaxError in JS).
let x = 1;
let x = 2;
print(x);
