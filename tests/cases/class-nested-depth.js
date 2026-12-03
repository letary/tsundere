// @skip: an own accessor, a conversion's toString / valueOf, a bound function and `call` / `apply` run nested on the native stack (`js.rs`), so a recursion through them raises "Maximum call stack size exceeded" after about 350 levels (DEFAULT_STACK_BUDGET), where node goes about 10,000 deep; a plain call, `new` or an inherited accessor recurses without that limit. Here: RangeError at the second print, all executors
// Recursion through getters and bound functions, 1000 levels deep.
class Node {
  constructor(v, next) {
    this.v = v;
    this.next = next;
  }
  get sum() {
    return this.v + (this.next ? this.next.sum : 0);
  }
}
let list = null;
for (let i = 1; i <= 1000; i++) list = new Node(i, list);
print(list.sum);
function count(n) {
  return n === 0 ? 0 : 1 + bound(n - 1);
}
const bound = count.bind(null);
print(bound(1000));
