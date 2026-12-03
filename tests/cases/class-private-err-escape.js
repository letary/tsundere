// @error: Invalid character in identifier
// An early error: `\u0023` is no `#`, and no identifier has a `#` in it (the parser
// takes `\u0023field` for an identifier named `#field`).
class C {
  \u0023field = 1;
}
