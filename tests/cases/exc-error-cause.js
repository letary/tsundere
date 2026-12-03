// new Error(message, { cause }) keeps the cause.
const inner = new RangeError("inner");
const outer = new Error("outer", { cause: inner });
print(outer.cause === inner, outer.cause.message);
