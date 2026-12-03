// encodeURI, encodeURIComponent, decodeURI, decodeURIComponent: what each escapes and keeps,
// code points as UTF-8 bytes, and the URIError of a lone surrogate or a malformed escape.
const strs = ["a b/c?d=e&f#g", "héllo wörld", "\u{1F600}", ";/?:@&=+$,#", "-_.!~*'()", "%", "100%"];
for (const s of strs) console.log(encodeURI(s), encodeURIComponent(s));
for (const s of ["%41%2f%3B%23", "%E2%82%AC", "%F0%9F%98%80", "a%20b", "%25"]) console.log(decodeURI(s), decodeURIComponent(s));
for (const s of ["%", "%4", "%zz", "%C0%80", "%ED%A0%80", "%F4%90%80%80", "%E2%82", "%80", "%E2%82%41", "%FF"]) {
  try { decodeURIComponent(s); console.log("ok", s); } catch (e) { console.log(e.name, e.message, s); }
}
try { encodeURIComponent("\uD800"); } catch (e) { console.log(e.name, e.message, e instanceof Error, Object.getPrototypeOf(URIError) === Error); }
try { encodeURI("a\uDC00b"); } catch (e) { console.log(e.name); }
console.log(encodeURI.length, encodeURI.name, decodeURIComponent.name);
console.log(new EvalError("m").name, EvalError("x").message, EvalError.prototype.name, Object.getPrototypeOf(EvalError.prototype) === Error.prototype);
