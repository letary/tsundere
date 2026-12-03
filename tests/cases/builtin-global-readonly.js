// @error: `NaN` is read-only
// NaN and Infinity are read-only properties of the global object: JS throws a TypeError when
// strict code assigns one; the compiler refuses it, as it refuses assigning a `const`.
NaN = 1;
