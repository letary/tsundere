// TypeScript's enums (compile/enums.rs): numeric ones with their reverse mapping, string ones,
// mixed, constant initialisers folded, computed ones, `const enum` as a plain enum, enums inside
// functions and blocks, two declarations of one enum adding to one object.
enum Color {
  Red,
  Green,
  Blue,
}
print(Color.Red, Color.Green, Color.Blue, Color[0], Color[2], JSON.stringify(Color));
enum Start {
  A = 3,
  B,
  C = 10,
  D,
}
print(Start.A, Start.B, Start.C, Start.D, Start[4], Start[11], Object.keys(Start).join());
enum Dir {
  Up = "UP",
  Down = "DOWN",
}
print(Dir.Up, Dir.Down, (Dir as any).UP, JSON.stringify(Dir));
enum Mixed {
  No = 0,
  Yes = "YES",
}
print(Mixed.No, Mixed.Yes, Mixed[0], JSON.stringify(Mixed));
// constant expressions, folded; references to earlier members, bare and qualified
enum Flags {
  None = 0,
  A = 1 << 0,
  B = 1 << 1,
  AB = A | B,
  C = Flags.AB << 1,
  Neg = -1,
  Not = ~A,
  Big = 1 << 31,
  Pow = 2 ** 10,
  Frac = 7 / 2,
  Mod = -7 % 3,
  Shr = -16 >>> 28,
  Par = (A + B) * 3,
  Idx = Flags["B"] + 100,
  Next,
}
print(Flags.None, Flags.A, Flags.B, Flags.AB, Flags.C, Flags.Neg, Flags.Not, Flags.Big, Flags.Pow, Flags.Frac, Flags.Mod, Flags.Shr, Flags.Par, Flags.Idx, Flags.Next);
print(Flags[3], Flags[-1], Flags[3.5], Flags[-2147483648]);
enum Strs {
  Hello = "hel" + "lo",
  Tpl = `tpl`,
  Ref = Hello,
}
print(Strs.Hello, Strs.Tpl, Strs.Ref, JSON.stringify(Strs));
// computed members run where the enum is declared, in order
let calls = 0;
const f = () => ++calls * 10;
enum Computed {
  X = f(),
  Y = f() + X,
  Z = "zz".length,
}
print(Computed.X, Computed.Y, Computed.Z, Computed[10], Computed[30], calls);
// const enum: an object like any enum
const enum Size {
  Small = 1,
  Large = 3,
}
print(Size.Small, Size.Large, Size.Small + Size.Large);
// in a function, and used by it
function name(c: Color): string {
  enum Local {
    First = 100,
    Second,
  }
  return Color[c] + ":" + Local[Local.Second] + ":" + Local.First;
}
print(name(Color.Blue), name(Color.Red));
// a member named by a string, a key that is no identifier
enum Odd {
  "with space" = 1,
  "a-b",
}
print(Odd["with space"], Odd["a-b"], Odd[2]);
// two declarations of one enum add to one object
enum Merged {
  A = 1,
}
enum Merged {
  B = 2,
}
print(Merged.A, Merged.B, Merged[1], Merged[2]);
// an enum in an object, a switch over its members, typeof
const pick = (c: Color) => {
  switch (c) {
    case Color.Red:
      return "r";
    case Color.Green:
      return "g";
    default:
      return "other";
  }
};
print(pick(Color.Red), pick(Color.Green), pick(Color.Blue), typeof Color, typeof Color.Red, typeof Dir.Up);
