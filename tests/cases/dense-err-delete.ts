// @error: an element of a dense array cannot be deleted
// A dense array has no holes: `delete` of an element of a variable declared f64[] is an error
// where the module shows it (a TypeError at run time elsewhere).
const a: f64[] = [1, 2];
delete a[0];
print(a.length);
