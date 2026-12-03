// Inner functions that recurse: an arrow stored in a const it calls, nested declarations that
// call each other before and after their text, a recursive helper that captures state.
function countdown(n) {
  let visits = 0;
  const go = (k) => {
    visits++;
    if (k > 0) go(k - 1);
  };
  go(n);
  return visits;
}
print(countdown(0), countdown(100));
function parity(n) {
  return ev(n);
  function ev(k) { return k === 0 ? 1 : od(k - 1); }
  function od(k) { return k === 0 ? 0 : ev(k - 1); }
}
print(parity(10), parity(7));
function sumTree(depth) {
  let nodes = 0;
  function walk(d) {
    nodes++;
    return d === 0 ? 1 : walk(d - 1) + walk(d - 1);
  }
  const leaves = walk(depth);
  return leaves * 10000 + nodes;
}
print(sumTree(0), sumTree(10));
function fibMemo(n) {
  const memo = [0, 1];
  const fib = (k) => {
    if (k < memo.length) return memo[k];
    const v = fib(k - 1) + fib(k - 2);
    memo.push(v);
    return v;
  };
  return fib(n);
}
print(fibMemo(10), fibMemo(70));
