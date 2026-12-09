// @env: TSUN_HOST=1
// Typed host functions of number arguments whose results are no number, called from `CallH`
// sites (tsun-dev's `host`, TSUN_HOST=1): a 3-vector `Struct` (an object of its fields, then an
// instance of the class with typed fields the script names), a `Float32Array`, a string. The fast entry makes
// them as the ordinary call does. Under node (--bless) `host` is a model in JS: the expected output.
class V3 {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
  len(): f64 {
    return Math.sqrt(this.x * this.x + this.y * this.y + this.z * this.z);
  }
}
const host = (globalThis as any).host ?? model();
function model() {
  let C: any = null;
  return {
    vec: (x: any) => {
      const f = [Math.fround(+x), 2, -1.5];
      const o = C ? Object.create(C.prototype) : {};
      o.x = f[0];
      o.y = f[1];
      o.z = f[2];
      return o;
    },
    arr3: (x: any) => new Float32Array([+x, 0.5, 2]),
    text: (a: any, b: any) => `${+a >>> 0}:${!!b}`,
    structClass: (c: any) => {
      C = c;
    },
  };
}
const twice = (f: () => string) => {
  for (let k = 0; k < 2; k++) print(f());
};
twice(() => JSON.stringify(host.vec(1.1)) + " " + (host.vec(0) instanceof V3) + " " + Object.keys(host.vec(-0)).join(""));
twice(() => {
  const a = host.arr3(0.1);
  return a.constructor.name + " " + a.length + " " + a.join(",");
});
twice(() => host.text(-1, "x") + " " + host.text(2 ** 32 + 7, 0) + " " + typeof host.text(1, 1));
// From here the results are instances of the class with typed fields.
host.structClass(V3);
twice(() => {
  const v = host.vec(3);
  return JSON.stringify(v) + " " + (v instanceof V3) + " " + v.len() + " " + Object.keys(v).join("");
});
// Many results, most of them garbage at once: their counts balance (the stats executors).
let s = 0;
let kept: any[] = [];
for (let i = 0; i < 3000; i++) {
  const v = host.vec(i);
  const a = host.arr3(i);
  s += v.x + v.len() + a[0] + host.text(i, i & 1).length;
  if (i % 1000 === 0) kept.push(v, a);
  if (i % 500 === 0) (globalThis as any).gc?.();
}
print(s, kept.length, kept.map((x) => (x instanceof V3 ? "v" : "a")).join(""));
