// `globalThis`: one object with the globals as properties, which a program can add to.
print(typeof globalThis, globalThis.Math === Math, globalThis.Array === Array, typeof globalThis.parseInt, globalThis.NaN !== globalThis.NaN);
print(Object.keys(globalThis).includes("Math"), "Math" in globalThis, "nope" in globalThis, globalThis.nope);
globalThis.__flag = { on: true };
function read() {
  return globalThis.__flag.on;
}
print(read(), Object.keys(globalThis).includes("__flag"), typeof globalThis.__missing);
delete globalThis.__flag;
print(globalThis.__flag, new globalThis.Error("made through it").message);
