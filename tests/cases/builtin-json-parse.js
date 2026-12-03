// JSON.parse: the whole grammar (whitespace is space, tab, CR, LF only; numbers without a leading
// +, a leading 0 or a bare point; strings with JSON's escapes and no raw control characters), a
// repeated name keeps the last value, "__proto__" is an ordinary name. Bad input is a SyntaxError
// with V8's message: a position with its line and column, or the token and the text around it.
// Nesting is bounded by memory, not by the stack.
const show = (v) => JSON.stringify(v);
function check(src) {
  try {
    return show(JSON.parse(src));
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
// values
print(check("0"), check("-0"), 1 / JSON.parse("-0"), check("1"), check("-12.5e-3"), check("1E3"), check("1e+2"), check("0.1"), check("123456789012345678901"));
print(check("1e400"), check("-1e400"), check("1e-400"), check("9007199254740993"), check("2.2250738585072014e-308"), check("0.30000000000000004"));
print(check("true"), check("false"), check("null"), check('""'), check('"abc"'), check('"é日😀"'), check("[]"), check("{}"));
print(check(' \t\r\n[ 1 , 2 ]\n'), check('{ "a" : 1 , "b" : [ ] }'), check('[[[[]]]]'), check('{"a":{"b":{"c":{}}}}'));
// strings and escapes
print(check('"\\"\\\\\\/\\b\\f\\n\\r\\t"'), check('"\\u0041\\u00e9\\u65e5"'), check('"\\uD83D\\uDE00"'), check('"\\ud800"'), check('"\\uDC00\\uD800"'), check('"\\u0000"'));
print(JSON.parse('"\\uD83D\\uDE00"').length, JSON.parse('"a\\u0062c"') === "abc", JSON.parse('"\\u00FF"').charCodeAt(0), check('"\u007f\u0080 "'));
// objects: order, repeated names, odd names
const o = JSON.parse('{"b": 1, "2": "two", "a": [1, "x"], "1": null, "": 0}');
print(show(Object.keys(o)), show(o), o[2], o[""]);
print(check('{"a": 1, "a": 2}'), check('{"__proto__": 1}'), Object.keys(JSON.parse('{"__proto__": {"x": 1}}')).length, check('{"a": {"a": {"a": 1}}}'));
const arr = JSON.parse('[1, "two", {"three": 3}, [4], true, null]');
print(arr.length, Array.isArray(arr), arr[2].three, arr[3][0], arr.indexOf(null), Array.isArray(JSON.parse("[[]]")[0]));
// ToString of the text
print(check(5), check(true), check(null), check(-0), check([1]), check(["[2]"]));
// errors: the end of the input
print(check(""), check(" "), check("["), check("[1,"), check('{"a":'), check("tru"), check("nul"), check('"\\'), check("fals"));
// errors with a position
print(check("{"), check("{,}"), check("{1:2}"), check("{'a':1}"), check('{"a":1,}'), check('{"a":1,'), check('{"a" 1}'), check('{"a"'));
print(check("[1 2]"), check('[1,"x""y"]'), check('{"a":1 "b"}'), check('{"a":1 2}'), check("[true false]"), check("[1e5x]"));
print(check('"abc'), check('"\\x"'), check('"\\u12"'), check('"\\u12G4"'), check('"\\uD800\\u'), check('"a\nb"'), check('"a\tb"'), check('["\u0001"]'));
print(check("01"), check("-01"), check("[01]"), check("-"), check("-a"), check("[-]"), check("1."), check("1.e5"), check("1e"), check("1e+"), check("1e-x"));
print(check("1 2"), check("[1] x"), check('{"a":1}x'), check("[1] "), check("[1,2]日"), check('"é" x'), check("tr1e"), check('tr"'));
// lines and columns: \n, \r and \r\n each end a line
print(check("[\n1,\n2\nx]"), check("[\r\n1,\r\n2\r\nx]"), check("[1]\n\n x"), check('{"a":[1,{"b":\n2,}]}'), check("[\r1 2]"));
// errors that quote the text: the whole of a short one, 10 units around the token in a long one
print(check("abc"), check(".5"), check("+1"), check("[1,]"), check("[nulx]"), check(" [1]"), check("[1,2,3,4,5,6,7,8,x]"), check("[1,2,3,4,5,6,7,8,9,]"));
print(check("[1,2,3,4,5,6,7,8,9,x]"), check("x[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17]"), check("[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15, x]"));
print(check("[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20, x, 22, 23, 24, 25, 26, 27, 28]"), check("[\r1,\r2,x]"), check("\r\r x"));
print(check("NaN"), check("Infinity"), check("undefined"), check(undefined), check({}), check(), check("-Infinity"), check("[NaN]"));
// a deep nesting parses (no recursion), and a long array
const depth = 50000;
let open = "";
let close = "";
for (let i = 0; i < 100; i++) {
  open += "[";
  close += "]";
}
let deepText = "";
for (let i = 0; i < depth / 100; i++) deepText += open;
deepText += "7";
for (let i = 0; i < depth / 100; i++) deepText += close;
let v = JSON.parse(deepText);
let levels = 0;
while (Array.isArray(v)) {
  v = v[0];
  levels++;
}
print(levels, v);
let list = "[";
for (let i = 0; i < 1000; i++) list += (i > 0 ? "," : "") + i;
list += "]";
const parsed = JSON.parse(list);
print(parsed.length, parsed[999], parsed.reduce((a, b) => a + b));
const e = (() => {
  try {
    JSON.parse("{");
  } catch (err) {
    return err;
  }
})();
print(e instanceof SyntaxError, e.name, Object.keys(e).length);
