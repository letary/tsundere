// @error: `g` is declared twice in one scope
// In strict code a function declared in a block is a lexical binding of the block: two of one
// name are a SyntaxError (at the top level of a function body they are allowed: fn-redeclare).
{
  function g() {
    return 1;
  }
  function g() {
    return 2;
  }
  print(g());
}
