// ToInt32 at a bitwise boundary, including a product rounded past 2^53.
function masked(x: i32, y: i32) {
  print((x + y) & 65535, (x - y) ^ 7, (x * y) | 0, (x + y) >>> 1);
}
masked(2147483647, 2147483647);
masked(-2147483648, 1);
masked(2147483647, 1);

function mixed(x, y: i32) {
  const a = x & 255;
  const b = y ^ x;
  const c = x >>> 0;
  print(a, b, c);
}
mixed(-1.5, 7);
mixed("258", 7);
mixed(undefined, 7);
try { mixed(1n, 7); } catch (e) { print(e.name); }

// Both operands are evaluated before the dynamic value is converted.
function order(x) {
  const result = x & (print("right"), 255);
  print(result);
}
order({ valueOf() { print("convert"); return 257; } });
