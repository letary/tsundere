// ToString of objects whose program defines no toString / valueOf anywhere they would be found:
// the fixed texts JS gives through Object.prototype.toString, Array.prototype.join and
// Error.prototype.toString. Properties with other names change nothing.
const plain = { a: 1, toStr: 2, valueOf2: 3 };
print("" + plain, `${plain}`, [plain, [plain]].join("|"), plain + 1);
const e = new TypeError("bad");
e.detail = { x: 1 };
print("" + e, [e, 1].join(), `${e}`);
const k = {};
k[plain] = 7;
print(k["[object Object]"]);
// a message names an object with a toString without calling it
const odd = { toString: function () { return "never"; } };
try {
  odd();
} catch (err) {
  print(err.name);
}
try {
  null[odd];
} catch (err) {
  print(err.name);
}
