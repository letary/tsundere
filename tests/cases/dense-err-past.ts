// @error: a write past the end of a dense array makes a hole
// `a[a.length + k] = e` with a positive literal k leaves holes: an error where it is visible.
const a: f64[] = [1];
a[a.length + 1] = 2;
print(a.length);
