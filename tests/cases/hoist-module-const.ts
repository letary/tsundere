// A module's constant that a function reads twice or in a loop is read once, at the function's
// start (compile/hoist.rs). What that must not change: a `let` the module writes is read each
// time; a generator reads the slot at each read; a name an inner function reads, a name the
// function declares, a parameter of the name; a call between two reads that changes the array's
// elements (the object is the same).
const table = new Float32Array(4);
let swapped = new Float32Array(2);
let quiet = new Int32Array(3);
const late = new Float64Array(2);
function* gen(): Generator<string> {
  yield late[0] + ":" + late[1];
  yield late[0] + ":" + late[1];
}
const g = gen();
const g1 = g.next().value;
late[0] = 5;
late[1] = 6;
console.log(g1, g.next().value);
table[0] = 1;
table[1] = 2;
table[2] = 3;
quiet[0] = 10;
function fill(v: number) {
  table[3] = v;
}
function sum(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    fill(i);
    s += table[0] + table[1] + table[2] + table[3] + quiet[0];
  }
  return s;
}
console.log(sum(4));
function swap(): number {
  const a = swapped[0];
  swapped = new Float32Array([7, 8]);
  return a + swapped[0] + swapped[1];
}
swapped[0] = 1;
console.log(swap(), swap());
function inner(): number {
  const f = () => table[0] + table[1];
  return f() + table[2] + table[2];
}
function shadow(table: number[]): number {
  return table[0] + table[1];
}
function own(): number {
  {
    const table = [100, 200];
    return table[0] + table[1];
  }
}
function both(flag: boolean): number {
  if (flag) {
    const quiet = [1000];
    return quiet[0] + quiet[0];
  }
  return quiet[0] + quiet[0];
}
console.log(inner(), shadow([40, 50]), own(), both(true), both(false));
class Reader {
  get pair(): number {
    return table[0] * 10 + table[1];
  }
  static twice(): number {
    return table[2] + table[2];
  }
}
console.log(new Reader().pair, Reader.twice());
