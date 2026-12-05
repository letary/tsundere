// @error: enum member `B` needs an initializer: the member before it is a string
// A member with no initialiser takes the one before it plus one: after a string member it has
// none (TypeScript's error 1061).
enum E {
  A = "a",
  B,
}
