// Reads of a string's or a number's properties that are its prototype's (interp/props.rs,
// `primitive_site`): a site cached for strings reads `String.prototype`'s slot (or one up its
// chain) while the prototypes keep their layout; what changes them (a method replaced, deleted,
// added, a getter defined, a property added up the chain, a new prototype for String.prototype)
// is seen at once, and a site that meets other receivers answers each as a lookup does.
function indexOfs(strs) {
  const out = [];
  for (const s of strs) out.push(s.indexOf("b"));
  return out.join();
}
print(indexOfs(["abc", "xbx", "b", "zzz"]));

// The method replaced mid-loop, then restored, then deleted (a TypeError calling undefined).
const original = String.prototype.indexOf;
const seen = [];
for (let k = 0; k < 8; k++) {
  const f = "abcb".indexOf;
  seen.push(f === original ? "orig" : typeof f === "function" ? f.call("abcb", "b") : String(f));
  if (k === 1) String.prototype.indexOf = function () { return "mine"; };
  if (k === 3) String.prototype.indexOf = original;
  if (k === 5) delete String.prototype.indexOf;
}
String.prototype.indexOf = original;
print(seen.join());

// A name no prototype has, then added on String.prototype, then on Object.prototype, then a getter.
const reads = [];
for (let k = 0; k < 10; k++) {
  reads.push(String("s".extra));
  if (k === 1) String.prototype.extra = "onString";
  if (k === 3) delete String.prototype.extra;
  if (k === 5) Object.prototype.extra = "onObject";
  if (k === 7) Object.defineProperty(String.prototype, "extra", { get() { return "getter of " + this; }, configurable: true });
}
delete String.prototype.extra;
delete Object.prototype.extra;
print(reads.join());

// Numbers: a method, a missing name, the method replaced.
const nums = [];
const toFixed = Number.prototype.toFixed;
for (let k = 0; k < 6; k++) {
  const n = k + 0.25;
  nums.push(n.toFixed(1), (k).toFixed(0), String(n.nothing));
  if (k === 2) Number.prototype.toFixed = function (d) { return "fixed" + d; };
}
Number.prototype.toFixed = toFixed;
print(nums.join());

// One site, receivers of several kinds: strings, numbers, booleans, objects with the name.
function anyValueOf(xs) {
  const out = [];
  for (const x of xs) out.push(typeof x.valueOf === "function" ? String(x.valueOf()) : String(x.valueOf));
  return out.join();
}
print(anyValueOf(["a", "b", 1, 2.5, true, { valueOf: 7 }, "c", 3]));
function atOf(xs) {
  const out = [];
  for (const x of xs) out.push(typeof x.at === "function" ? x.at(-1) : x.at);
  return out.join("|");
}
print(atOf(["ab", "cd", { at: "own" }, "ef", 5]));

// String.prototype given another prototype, then its own back.
const proto = Object.getPrototypeOf(String.prototype);
const chain = [];
for (let k = 0; k < 6; k++) {
  chain.push(String("q".hasOwnProperty === Object.prototype.hasOwnProperty), String("q".special));
  if (k === 1) Object.setPrototypeOf(String.prototype, { special: "swapped", __proto__: proto });
  if (k === 3) Object.setPrototypeOf(String.prototype, proto);
}
print(chain.join());

// A method of a string's, called through the cached read, in a loop that makes the strings.
let total = 0;
for (let i = 0; i < 50; i++) total += ("x" + i).indexOf("1") + ("" + i).length;
print(total);
