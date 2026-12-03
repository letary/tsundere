// @skip: console prints an object as ToString gives it ("[object Object]", "1,2,3"), not as node's inspector does ("{ a: 1 }", "[ 1, 2, 3 ]"): a deliberate limit (crates/builtins/README.md); %o, %O and %j, which exist to inspect, end the program; all executors
// node prints objects with its inspector.
console.log({ a: 1, b: "x" }, [1, 2, 3], ["a"], [], {});
console.log("%s and %o", [1, 2], { k: [1] });
console.log("%j", { a: [1, "x"] });
