// @jit: reads, typeofs, viaGetter
// Names of the global object read by compiled code (`GetGlobal`, which compiled code calls the
// VM for with no step around it): a property put there, replaced, deleted (a ReferenceError
// caught by the caller), its object growing new properties, `typeof` of a name not defined, and
// an accessor on the global object, which runs JS and may throw.
const check = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
(globalThis as any).g1 = 1;
(globalThis as any).api = { k: 2 };
function reads(n: i32): string {
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    out += g1 + ":" + api.k + " ";
    if (i === 1) (globalThis as any).g1 = "two";
    if (i === 2) (globalThis as any).api = { k: "three" };
    if (i === 3) for (let j = 0; j < 40; j++) (globalThis as any)["extra" + j] = j;
    if (i === 4) delete (globalThis as any).g1;
  }
  return out;
}
print(check(() => reads(4)));
print(check(() => reads(8)));
(globalThis as any).g1 = 1;
function typeofs(n: i32): string {
  let out = "";
  for (let i: i32 = 0; i < n; i++) {
    out += typeof notDefinedAnywhere + "/" + typeof g1 + " ";
    if (i === 1) delete (globalThis as any).g1;
  }
  return out;
}
print(typeofs(3));
let calls = 0;
Object.defineProperty(globalThis, "viaAccessor", {
  get() {
    calls++;
    if (calls > 3) throw new Error("getter " + calls);
    return calls * 10;
  },
  configurable: true,
});
function viaGetter(n: i32): string {
  let s = "";
  for (let i: i32 = 0; i < n; i++) s += viaAccessor + " ";
  return s;
}
print(check(() => viaGetter(3)), check(() => viaGetter(3)));
