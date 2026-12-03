// A builtin constructor's statics are its own properties, not enumerable: Object.keys of the
// constructor is empty, hasOwnProperty / Object.hasOwn / `in` find them, for..in and
// JSON.stringify skip them; they can be replaced and deleted like any property.
print(Object.keys(Array).length, Object.keys(Object).length, Object.keys(Math).length, JSON.stringify(Math));
print(Array.hasOwnProperty("isArray"), Object.hasOwn(Array, "from"), "of" in Array, Array.hasOwnProperty("map"));
print(Object.hasOwn(Math, "max"), Object.hasOwn(Number, "isInteger"), Object.hasOwn(String, "fromCharCode"), Object.hasOwn(JSON, "parse"));
const ks = [];
for (const k in Array) ks.push(k);
for (const k in Math) ks.push(k);
print(ks.length, Object.entries(Number).length);
print(Array.prototype.hasOwnProperty("map"), Object.keys(Array.prototype).length, "map" in [], Object.hasOwn([], "map"));
// A program's own static is enumerable; a builtin's stays hidden next to it.
Array.extra = 1;
print(Object.keys(Array).join(), Array.isArray([]));
const isArray = Array.isArray;
Array.isArray = (x) => "replaced";
print(Array.isArray([]), Object.keys(Array).join());
delete Array.isArray;
print(Array.isArray, Object.hasOwn(Array, "isArray"), isArray([1]));
Array.isArray = isArray;
delete Array.extra;
print(Array.isArray([]), Object.keys(Array).length);
// Length and name of the statics are their table's.
print(Array.from.length, Array.from.name, Math.max.length, Object.assign.name);
