// Captures: groups that take no part are undefined, nested and repeated groups keep their last
// iteration, back references, lookahead and lookbehind; named groups (`groups` has a null
// prototype, its keys in the pattern's order, a name used twice in alternatives); `indices`
// with the d flag; the keys of a match array.
const j = (v) => JSON.stringify(v);
const m = /(a)|(b)/.exec("b");
print(j([...m]), m.length, m[1] === undefined, 1 in m, m.groups);
print(j([.../((a)|(b))+/.exec("ab")]), j([.../(z)?(\d)/.exec("5")]), j([.../(a*)+/.exec("b")]));
print(j([.../(\w)\1/.exec("abccd")]), j([.../(?<q>['"]).*?\k<q>/.exec(`say "hi" 'x'`)]), j([.../(a)\2(b)/.exec("ab")]));
print(j([.../\d+(?=px)/.exec("12em 34px")]), j([.../\d+(?!px|\d)/.exec("12px 34em")]), j([.../(?<=\$)\d+/.exec("€5 $7")]), j([.../(?<!\$)\b\d+/.exec("$5 7")]));

const date = /(?<year>\d{4})-(?<month>\d{2})(?:-(?<day>\d{2}))?/;
const d = date.exec("on 2024-03 and");
print(d.index, d[0], j(d.groups), Object.getPrototypeOf(d.groups) === null, Object.keys(d.groups).join(","), d.groups.day);
print(Object.keys(d).join(","), d.input, "groups" in d, typeof d.groups.toString);
const dup = /(?<x>a)|(?<x>b)/;
print(j(dup.exec("b").groups), j(dup.exec("a").groups), dup.exec("b").length);
const { groups: { year, month } } = date.exec("1999-12-31");
print(year, month);
print(j(/(?<ä>x)(?<$b>y)/.exec("xy").groups));

// indices
const di = /(a)(?<n>b)?(c)/d.exec("zzac");
print(j(di.indices), j(di.indices.groups), di.indices.length, Object.keys(di).join(","));
print(/x/d.exec("x").indices.groups, j(/x/.exec("x").indices), /x/d.hasIndices);
// arrays from exec are arrays
const a = /(\d)(\d)/.exec("12");
print(Array.isArray(a), a.slice(1).join("+"), a.map((x) => x * 2).join(), [...a].length, a.join("|"));
const [, first, second] = /(\w+)\s(\w+)/.exec("hello world");
print(first, second);
// many groups
const many = new RegExp("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)(l)");
const mm = many.exec("abcdefghijkl");
print(mm.length, mm[12], mm[10]);
