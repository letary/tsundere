// A module's constant folded where it is read (compile/scope.rs, "The temporal dead zone") is found
// by its binding, not its name: a parameter, a local, a `var`, a catch variable, a class, an inner
// function, a loop's variable, a pattern's name, a block's or a clause's binding of the same name
// is that binding, read as it is.
const N = 1, M = 2, K = 3, Q = 4, R = 5, W = 6, X = 7, Y = 8, V = 9, U = 10;

function param(N: number): string {
  return [N, N === 1, N + 1, N << 1].join(" ");
}
function local(): string {
  const M = 20;
  let K = 30;
  K++;
  return [M, K, M === 2, K > 3].join(" ");
}
function hoisted(): string {
  const before = typeof Q === "undefined" ? "undef" : String(Q);
  var Q = 40;
  return before + " " + Q + " " + (Q === 4);
}
function caught(): string {
  try {
    throw 50;
  } catch (R) {
    return [R, R === 5, R + 1].join(" ");
  }
}
function classes(): string {
  class W {
    static v = 60;
  }
  return [typeof W, W.v, (W as unknown) === 6].join(" ");
}
function inner(): string {
  function X(): number {
    return 70;
  }
  return [typeof X, X(), (X as unknown) === 7].join(" ");
}
function loops(): string {
  const out: number[] = [];
  for (let Y = 100; Y < 103; Y++) out.push(Y);
  for (const V of [90, 91]) out.push(V);
  out.push(Y, V);
  return out.join(" ");
}
function pattern({ U }: { U: number }, [N, M]: number[]): string {
  return [U, N, M, U === 10, N === 1].join(" ");
}
function blocks(flag: boolean): string {
  const out: unknown[] = [N];
  {
    const N = 11;
    out.push(N, N === 1);
  }
  if (flag) {
    let M = 22;
    out.push(M);
  }
  out.push(M);
  switch (out.length) {
    case 4: {
      const K = 33;
      out.push(K);
    }
    case K:
      out.push("K" + K);
  }
  return out.join(" ");
}
function closure(K: number): () => string {
  return () => [K, K === 3, typeof K].join(" ");
}
function arrows(): string {
  const f = (Q: number) => Q * 2;
  const g = (x: number) => x * Q;
  return f(5) + " " + g(5);
}
function nested(): string {
  const R = 500;
  function deeper(): number {
    return R + 1;
  }
  const back = () => R === 5;
  return deeper() + " " + back();
}
const O = { N: 1000, M() { return N + this.N; } };
console.log(param(13), "|", param(1), "|", local(), "|", hoisted(), "|", caught());
console.log(classes(), "|", inner(), "|", loops(), "|", pattern({ U: 77 }, [88, 99]), "|", pattern({ U: 10 }, [1, 2]));
console.log(blocks(true), "|", blocks(false), "|", closure(42)(), "|", closure(3)(), "|", arrows(), "|", nested(), "|", O.M());
console.log(N, M, K, Q, R, W, X, Y, V, U);
