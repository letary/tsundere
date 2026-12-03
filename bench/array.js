// A number array: built with push, indexed in loops, summed through callbacks that capture and
// mutate a variable of the enclosing function.
function forEach(arr, fn) {
  for (let i = 0; i < arr.length; i++) {
    fn(arr[i], i);
  }
}

function reduce(arr, fn, init) {
  let acc = init;
  for (let i = 0; i < arr.length; i++) {
    acc = fn(acc, arr[i]);
  }
  return acc;
}

function main() {
  const n = 100000;
  let total = 0;
  for (let round = 0; round < 20; round++) {
    const a = [];
    for (let i = 0; i < n; i++) {
      a.push((i * 7 + round) % 1000);
    }
    let sum = 0;
    forEach(a, (v, i) => {
      sum += v * (i & 3);
    });
    for (let i = 0; i < n; i++) {
      a[i] = a[i] + 1;
    }
    const s2 = reduce(a, (acc, v) => acc + v, 0);
    total += sum + s2;
  }
  return total;
}
