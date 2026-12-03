// RegExp's [Symbol.split] and [Symbol.matchAll] make their splitter / matcher through the species
// constructor, read after the string's conversion and before `flags`.
const log = [];
const re = /b/g;
re.constructor = {
  get [Symbol.species]() {
    log.push("species");
    return function (pattern, flags) {
      log.push("new " + flags);
      return new RegExp(pattern, flags);
    };
  },
};
console.log("abcbd".split(re).join("|"), log.join(","));
log.length = 0;
console.log([..."abcb".matchAll(re)].map((m) => m.index).join(), log.join(","));
const bad = /x/;
bad.constructor = { [Symbol.species]: 5 };
try { "x".split(bad); } catch (e) { console.log(e.name); }
const nul = /,/;
nul.constructor = { [Symbol.species]: null };
console.log("a,b".split(nul).length);
const prim = /,/;
prim.constructor = "string";
try { [..."a,b".matchAll(new RegExp(prim, "g"))]; console.log("copy is fine"); } catch (e) { console.log(e.name); }
try { RegExp.prototype[Symbol.matchAll].call(Object.assign(/,/g, { constructor: 1 }), "a,b"); } catch (e) { console.log(e.name); }
class Sub extends RegExp {}
console.log("a1b2".split(new Sub("\d")).join(), Sub[Symbol.species] === Sub);
