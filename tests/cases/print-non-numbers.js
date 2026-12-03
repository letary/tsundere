// print uses String(x) for every argument: an object, arrays (nested, empty, with null and
// undefined elements as empty), strings. A function's text is in str-function-tostring.js.
print({ a: 1 }, [1, 2, 3], [], [[1, 2], [3]], [1, undefined, null, 2.5]);
print("text", "", "two words", ["a", "b"], [""], [[]], [{}], "end");
