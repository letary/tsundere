// @error: a longer length makes holes in a dense array
// `a.length = n` past the length of the literal the variable was made with, when nothing else
// changes its length.
const a: f64[] = [1, 2];
a.length = 5;
print(a[0], a.length);
