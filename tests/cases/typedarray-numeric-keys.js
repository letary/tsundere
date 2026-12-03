// A typed array's keys that are numbers (or a number's text: "-0", "1.5", "-1", "NaN") are its
// elements or nothing: never an ordinary property, never looked up on the prototype. `in` and
// for..in see the elements; an element cannot be deleted.
const t = new Int8Array(2);
t[-1] = 5; t[1.5] = 6; t["-0"] = 7; t[5] = 8; t["2"] = 9; t[NaN] = 1; t["Infinity"] = 2;
console.log(Object.keys(t).join(), t[-1], t["1.5"], "-1" in t, "-0" in t, 5 in t, 1 in t, t.hasOwnProperty("-1"));
Int8Array.prototype["-1"] = "proto";
Int8Array.prototype["1.50"] = "not a number's text";
console.log(t[-1], t["-1"], t["1.50"], t.foo, delete t[-1], delete t["foo"], Reflect.defineProperty(t, "-1", { value: 1 }), Reflect.defineProperty(t, "x", { value: 1 }), t.x);
delete Int8Array.prototype["-1"];
console.log(Object.getOwnPropertyDescriptor(t, "1.5"), JSON.stringify(Object.getOwnPropertyDescriptor(t, "0")));
console.log(Reflect.has(t, "Infinity"), Reflect.has(t, "NaN"), Reflect.has(t, "1e3"), Reflect.has(t, "0.0"), "0.0" in t, t["0.0"] === undefined);
const u = new Float64Array([1, 2, 3]);
const seen = [];
for (const k in u) seen.push(k);
console.log(seen.join(), 2 in u, "2" in u, 3 in u, Reflect.has(u, 0));
try { delete u[0]; } catch (e) { console.log(e.name); }
console.log(delete u[3], delete u["-0"], Reflect.deleteProperty(u, 1), u.join());
let converted = 0;
t[-5] = { valueOf() { converted++; return 1; } };
t["1.5"] = { valueOf() { converted++; return 1; } };
console.log(converted, Object.keys(t).length);
try { Object.defineProperty(t, "-0", { value: 1 }); } catch (e) { console.log(e.name); }
