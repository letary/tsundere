// @skip: unsupported: a WeakMap keeps an entry as a property of its key, which an array (no named properties) cannot hold, so an array as a WeakMap key or WeakSet value ends the program (weak.rs), all executors
const wm = new WeakMap();
const a = [1, 2];
wm.set(a, "array");
print(wm.get(a), wm.has([1, 2]));
