// @error: is i32, but this literal is not an int32
// A literal outside the int32 range (or fractional, or -0) is not an i32.
const big: i32 = 2147483648;
