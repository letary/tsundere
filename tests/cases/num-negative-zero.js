// -0 is a double: every operation that yields it must produce it. String(-0) is "0", so it is
// shown through 1 / x (-Infinity).
function inv(x) { return 1 / x; }
const zero = 0;
const one = 1;
const five = 5;
print(-zero, inv(-zero), inv(zero), inv(-0), inv(0));
// products: a zero with a negative factor
print(inv(zero * -1), inv(-1 * zero), inv(zero * -five), inv(-five * zero), inv(-one * 0), inv(0 * -one));
print(inv(zero * five), inv(-zero * -five), inv(-zero * five), inv(-2147483648 * zero));
// remainder: the sign of the dividend
print(inv(-4 % 2), inv(-five % five), inv(-zero % five), inv(zero % -five), inv(4 % -2));
// sums and differences
print(inv(-zero + 0), inv(-zero - 0), inv(0 - zero), inv(-zero + -zero), inv(zero - zero));
// unary minus of an int zero, of an expression, twice
print(inv(-(one - one)), inv(-(-zero)), inv(-(zero)));
// division
print(inv(zero / -five), inv(-zero / five), inv(-1 / (1 / zero)));
// comparisons: -0 equals 0
print(-zero === 0, -zero === zero, -zero < 0, -zero > 0, -zero <= 0, -zero >= 0, -zero !== 0);
// falsy
const nz = -zero;
print(nz ? 1 : 2, !nz, nz || 3, nz && 4);
// the sign survives a store into a variable, an object, an array, a closure
const o = { v: nz };
const a = [nz];
const get = () => nz;
print(inv(o.v), inv(a[0]), inv(get()));
// a bitwise operation turns it into the int 0
print(inv(nz | 0), inv(~~nz), inv(nz >> 0), inv(nz >>> 0));
print(inv(Math.sqrt(-zero)));
