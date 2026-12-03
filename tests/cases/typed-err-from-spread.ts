// @error: is f64, but this value is dynamic: convert it with f64(x)
// A property of a spread copy, or of an object built with computed keys, is dynamic.
const a = { x: 1 };
const b = { ...a, ["y"]: 2 };
const y: f64 = b.y;
