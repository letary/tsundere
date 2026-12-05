// A bare name the compiler finds no binding for is read from the global object through a cache
// (`get_global`): every change of that object's layout must be seen by the next read.
const g: any = globalThis;
function read(): any { return hostValue; }
function readOther(): any { return otherValue; }
function probe(): string { return typeof lateValue; }

function round(label: string) {
  g.hostValue = 1;
  g.otherValue = "a";
  const out: any[] = [read(), read(), readOther()];
  // A new value in the same slot.
  g.hostValue = 2;
  out.push(read());
  // Deleted: a ReferenceError, and `typeof` is quiet.
  delete g.hostValue;
  try { read(); out.push("read"); } catch (e: any) { out.push(e.name); }
  // Back, in another slot.
  g.filler = 0;
  g.hostValue = 3;
  out.push(read(), readOther());
  // A getter in its place.
  let n = 10;
  Object.defineProperty(g, "hostValue", { get() { return n++; }, configurable: true });
  out.push(read(), read());
  // A data property again.
  Object.defineProperty(g, "hostValue", { value: 4, writable: true, configurable: true });
  out.push(read());
  // Not there yet, then there.
  out.push(probe());
  g.lateValue = 1;
  out.push(probe());
  delete g.lateValue;
  delete g.filler;
  delete g.hostValue;
  delete g.otherValue;
  console.log(label, out.join(" "));
}

round("few");
// Past the limit the global object is a table changed in place.
for (let i = 0; i < 200; i++) g["pad" + i] = i;
round("many");
// Half of its names gone: the slots are squeezed, the values move.
g.hostValue = 7;
g.otherValue = "b";
console.log("before", read(), readOther());
for (let i = 0; i < 200; i++) delete g["pad" + i];
console.log("after", read(), readOther());
// Inherited from the global object's prototype: never cached as its own.
function inherited(): any { return protoValue; }
Object.getPrototypeOf(g).protoValue = "p";
console.log(inherited(), inherited());
g.protoValue = "own";
console.log(inherited());
delete g.protoValue;
console.log(inherited());
