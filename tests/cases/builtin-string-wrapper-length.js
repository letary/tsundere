// A String object's length is read-only, hidden and fixed.
const s = new String("ab");
const d = Object.getOwnPropertyDescriptor(s, "length");
console.log(d.value, d.writable, d.enumerable, d.configurable, s.length);
try { s.length = 5; } catch (e) { console.log(e.name); }
console.log(Object("xyz").length, JSON.stringify(Object.getOwnPropertyDescriptor(Object("q"), "length")));
