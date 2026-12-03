// @error: a dense array's literal has a hole
// The literal of a place declared i32[] has no holes.
const a: i32[] = [1, , 3];
print(a.length);
