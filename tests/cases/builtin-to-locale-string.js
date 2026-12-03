// toLocaleString without locale data: Object's calls toString, Array's and the typed arrays' join
// each element's toLocaleString() with ",", a string's toLocaleLowerCase / toLocaleUpperCase are
// the plain ones.
console.log([1, "a", null, undefined, [2, 3], { toLocaleString() { return "L"; } }].toLocaleString());
console.log(Object.prototype.toLocaleString.call({ toString() { return "T"; } }), ({}).toLocaleString());
console.log(Object.prototype.toLocaleString.call(true), Object.prototype.toLocaleString.call("s"));
try { Object.prototype.toLocaleString.call(undefined); } catch (e) { console.log(e.name); }
// (What arguments reach an element's toLocaleString is Intl's: none without it, as here.)
const cyc = [1, 2];
cyc.push(cyc);
console.log(cyc.toLocaleString());
console.log(Array.prototype.toLocaleString.call({ length: 2, 0: "a", 1: "b" }), Array.prototype.toLocaleString.call("ab"));
try { [{ toLocaleString: 1 }].toLocaleString(); } catch (e) { console.log(e.name); }
try { [{ toLocaleString() { throw new RangeError("r"); } }].toLocaleString(); } catch (e) { console.log(e.name, e.message); }
// Small integers only: a number's text with Intl is the machine's locale's.
console.log(new Int8Array([1, 2, 3]).toLocaleString(), new Uint8Array(0).toLocaleString() === "");
try { Int8Array.prototype.toLocaleString.call([1]); } catch (e) { console.log(e.name); }
console.log("İSTANBUL ß".toLocaleLowerCase(), "straße ǆ".toLocaleUpperCase(), "Ab".toLocaleLowerCase("tr"));
for (const [o, n] of [[String.prototype, "toLocaleLowerCase"], [String.prototype, "toLocaleUpperCase"], [Array.prototype, "toLocaleString"], [Object.prototype, "toLocaleString"], [Number.prototype, "toLocaleString"], [Object.getPrototypeOf(Int8Array.prototype), "toLocaleString"]]) {
  console.log(n, o[n].length, o[n].name, Object.getOwnPropertyDescriptor(o, n).enumerable);
}
// Number.prototype.toLocaleString: the type check (the text is locale data's: see the engine case).
try { Number.prototype.toLocaleString.call("1"); } catch (e) { console.log(e.name); }
console.log(typeof (5).toLocaleString());
