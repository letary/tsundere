// ToPrimitive calls the program's toString / valueOf: own, inherited, on an array's prototype.
const o = { toString: function () { return "custom"; } };
print("" + o, `${o}`, [o].join(), [o, o] + "");
const v = { valueOf: function () { return 5; } };
print(v + 1, v * 2, `${v}`);
const proto = { toString: function () { return "inherited"; } };
const e = new Error("m");
e.toString = function () { return "own error text"; };
print("" + e, proto.toString());
const k = {};
k[o] = 1;
print(k.custom);
