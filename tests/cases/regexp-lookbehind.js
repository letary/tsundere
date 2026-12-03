// Lookbehind: its body is matched right to left, so of two greedy groups the one nearest the
// position takes most; captures inside it stay after it (positive) or are undefined (negative);
// back references inside it read what is already captured to their right; a lookahead inside a
// lookbehind reads forward; variable length; at the start of the input; with u a surrogate pair
// is one character behind the position.
const j = (v) => JSON.stringify(v);
print(j(/(?<=(\d+)(\d+))$/.exec("1053")), j(/(?<=(\d+?)(\d+?))$/.exec("1053")), j(/(?<=\$)\d+(\.\d*)?/.exec("cost $10.53")));
print(j(/(?<!\$)\b\d+/.exec("$10 20")), j(/(?<!(a))b/.exec("abcb")), j(/(?<=(a))b/.exec("ab")));
print(j(/(?<=(a)\1)b/.exec("aab")), j(/(?<=\1(a))b/.exec("aab")), j(/(?<=(?=ab)a)b/.exec("ab")), j(/(?<=a(?!b))./.exec("abac")));
print(j("a,bb,c".match(/(?<=^|,)\w+/g)), j("x1y22z".match(/(?<=\d)\D/g)), j("ab12cd34".replace(/(?<=[a-z])(?=\d)/g, "-")));
print(j(/(?<=(?<a>\w){3})f/.exec("abcdef").groups), j(/(?<=([abc])+)d/.exec("abcd")), j(/(?<=(ab|a)*)c/.exec("ababc")));
print(j(/(?<=^.)x/.exec("\u{1F600}x")), j(/(?<=^.)x/u.exec("\u{1F600}x")), j(/(?<=^..)x/.exec("\u{1F600}x")), /(?<=\u{1F600})x/u.test("\u{1F600}x"));
print(j(/(?<=(\w)\1)x/i.exec("aAx")), j(/(?<=[a-z]{3})\d/i.exec("ABC1")), j(/(?<=\bfoo)bar/.exec("xfoobar foobar")));
print(j(/(?<=a|bc|def)x/g[Symbol.replace]("ax bcx defx zx", "!")), j("abc".match(/(?<=)./g)), j(/(?<!^)\w/g[Symbol.match]("abc")));
print(j(/(?<=(?<!b)a)c/.exec("bac ac")), j(/(?<=a(?<=b.))c/.exec("abc bac")), j(/^(?<=)a/.exec("a")));
