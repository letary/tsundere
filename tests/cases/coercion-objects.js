// An object where a number is needed goes through ToPrimitive: an array through its join, a
// plain object to "[object Object]" (NaN).
print([5] * 2, [] - 1, [" 7 "] / 7, [1, 2] * 1, {} * 1, -[3], +[], +{});
print([2] < 3, [10] > [9], ({}) < 1, Math.sqrt([16]), [8] | 1, ~[1]);
