// Wrapper objects in JSON.stringify (a value, a replacer list's name, the space) and in
// Object.prototype.toString; the holder of a replacer function is defined, not assigned.
console.log(JSON.stringify(new Number(8.5)), JSON.stringify(new String("str")), JSON.stringify(new Boolean(false)), JSON.stringify(Object(true)));
console.log(JSON.stringify({ a: new Number(1), b: [new String("x")] }));
const n = new Number(3);
n.valueOf = () => 7;
const s = new String("s");
s.toString = () => "t";
console.log(JSON.stringify([n, s]));
console.log(JSON.stringify({ toString: 2, a: 1 }, [new String("toString")]), JSON.stringify({ 1: "one", 2: "two" }, [new Number(1)]));
console.log(JSON.stringify({ a: [1] }, null, new Number(2)), JSON.stringify({ a: [1] }, null, new String("--")));
console.log(Object.prototype.toString.call(Object(1)), Object.prototype.toString.call(new String("")), Object.prototype.toString.call(new Boolean(true)));
Object.defineProperty(Object.prototype, "", { set(v) { console.log("setter ran"); }, configurable: true });
console.log(JSON.stringify(5, (k, v) => v));
delete Object.prototype[""];
