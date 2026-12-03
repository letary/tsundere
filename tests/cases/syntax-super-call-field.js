// @error: 'super' keyword unexpected here
// `super(...)` belongs to a derived constructor: in an arrow of a field initialiser it is an
// early error.
class A {}
class B extends A {
  x = () => super();
}
