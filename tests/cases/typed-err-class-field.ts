// @error: typed fields are not supported yet
// A static field's declared type is trusted by nothing (an instance's field declared `f64` is a
// typed field: class-typed-fields.ts), so it is rejected.
class V {
  static x: f64 = 0;
}
