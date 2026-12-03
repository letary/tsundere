// @error: typed fields are not supported yet
// A field's declared type is a struct class's only (struct-fields.ts): on any other class it would
// be trusted by nothing, so it is rejected.
class V {
  x: f64 = 0;
}
