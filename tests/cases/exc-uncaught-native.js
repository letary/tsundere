// @uncaught: Uncaught TypeError: Cannot convert undefined or null to object
// A native function's error that no handler catches.
const push = [].push;
const kept = [{ a: 1 }];
push(kept);
