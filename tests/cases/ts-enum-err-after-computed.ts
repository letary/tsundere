// @error: enum member `B` needs an initializer: the member before it is computed
// After a computed member nothing is known to add one to (TypeScript's error 1061).
enum E {
  A = Math.floor(2.5),
  B,
}
