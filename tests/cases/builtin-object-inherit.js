// Every plain object inherits hasOwnProperty, toString and valueOf from Object.prototype.
const o = { a: 1 };
print(o.hasOwnProperty("a"), o.hasOwnProperty("b"), o.toString(), o.valueOf() === o);
print(JSON.parse('{"x": 1}').hasOwnProperty("x"), Object.fromEntries([["y", 2]]).hasOwnProperty("y"));
print([].hasOwnProperty("length"), new Error("m").hasOwnProperty("message"), Math.hasOwnProperty("abs"));
print("" + o, o + "!", `${o}`);
