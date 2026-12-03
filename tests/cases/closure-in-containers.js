// Closures stored in arrays and objects, called later through them; objects whose methods share
// the state of the function that built them.
function makeAccount(balance) {
  return {
    deposit: (v) => {
      balance += v;
      return balance;
    },
    withdraw: (v) => {
      if (v > balance) return -1;
      balance -= v;
      return balance;
    },
    balance: () => balance,
  };
}
const acc = makeAccount(100);
const other = makeAccount(5);
print(acc.deposit(50), acc.withdraw(500), acc.withdraw(30), other.balance(), acc.balance());
const table = [];
for (let i = 0; i < 4; i++) {
  const scale = i + 1;
  table.push({ f: (x) => x * scale, g: () => scale });
}
let s = 0;
for (let i = 0; i < table.length; i++) s = s * 10 + table[i].f(2) - table[i].g();
print(s);
// a closure replaced in its container, and an array of closures over one variable
function cells() {
  let v = 1;
  const fs = [() => v, () => v * 2, () => (v = v + 1)];
  fs[2]();
  fs[0] = () => v * 100;
  return fs[0]() + fs[1]();
}
print(cells());
const nested = { a: { b: [() => 3, () => ({ c: () => 4 })] } };
print(nested.a.b[0](), nested.a.b[1]().c());
