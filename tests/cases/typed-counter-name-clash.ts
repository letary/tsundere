// A function's local named like a loop counter elsewhere does not touch that counter.
function helper(): i32 {
  let i: i32 = 5;
  return i;
}
let s: i32 = 0;
for (let i: i32 = 0; i < 10; i++) s = i32(s + i);
function outer(n: i32): i32 {
  const inner = () => {
    let k = 1;
    return k;
  };
  let t: i32 = 0;
  for (let k: i32 = 0; k < n; k++) t = i32(t + k);
  return i32(t + i32(inner()));
}
print(s, helper(), outer(5));
