// @skip: the gates f64 / i32 are compiled forms, not bindings: `typeof f64` is "undefined" (the SDK, and node's prelude here, define them as functions), all executors
// typeof of the gates, which are ordinary functions in a browser.
print(typeof f64, typeof i32);
