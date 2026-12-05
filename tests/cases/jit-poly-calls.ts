// @jit: callAll, addProps
// A call site of compiled code that meets methods of several classes (`SITE_POLY`): each callee
// tested as a direct call needs (compiled code, its parameters the call's arguments, no
// generator or async function) and entered, else called through the VM: an interpreted method,
// one of another arity, a rest parameter, a generator, a method replaced, one that throws, a
// recursion through the site. Then properties added by compiled code (`SetPropAdd` inline): the
// add proved by the shape and the prototype epoch, a setter appearing up the chain, an object
// made non-extensible, a frozen one.
const check = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
class A {
  k: number = 1;
  f(x: f64): f64 {
    return x + 1;
  }
}
class B {
  k: number = 2;
  f(x: f64): f64 {
    return x * 2;
  }
}
class C {
  k: number = 3;
  f(x: f64): f64 {
    return x - 3;
  }
}
// Not compiled (no type), another arity, a rest parameter, a generator.
const plain = { f: (x: any) => "p" + x };
const arity = { f: (x: any, y: any) => x + (y === undefined ? 100 : y) };
const rest = { f: (...xs: any[]) => xs.length };
const gen = {
  *f(x: any) {
    yield x;
  },
};
const thrower = {
  f(x: f64): f64 {
    if (x > 2) throw new RangeError("thrower " + x);
    return -x;
  },
};
function callAll(xs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < xs.length; i++) {
      const v = xs[i].f(r);
      if (r === n - 1) out += (typeof v === "object" ? "gen:" + v.next().value : v) + " ";
    }
  }
  return out;
}
print(callAll([new A(), new B(), new C()], 4));
print(callAll([new A(), new B(), plain, arity, rest, gen, new C()], 3));
print(check(() => callAll([new A(), new B(), thrower], 5)));
// A method replaced on the prototype while the site is polymorphic.
const xs = [new A(), new B(), new C()];
print(callAll(xs, 2));
(B.prototype as any).f = function (x: f64): f64 {
  return x * 1000;
};
print(callAll(xs, 2));
// A recursion through a polymorphic site.
class Even {
  f(x: f64): f64 {
    return x <= 0 ? 0 : f64(odd.f(x - 1)) + 1;
  }
}
class Odd {
  f(x: f64): f64 {
    return x <= 0 ? 0 : f64(even.f(x - 1)) + 10;
  }
}
const even = new Even();
const odd = new Odd();
print(callAll([even, odd, new A()], 6));

// Properties added by compiled code.
function addProps(n: i32, proto: any): string {
  let out = "";
  let t: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    t = t * 0.5 + i * 1.5 - (t + 1) / 4 + i * i * 0.25;
    const o: any = Object.create(proto);
    o.a = i;
    o.b = "s" + i;
    o.c = { i };
    if (i === 2) Object.defineProperty(proto, "b", { set(this: any, v: any) { this.seen = v; }, configurable: true });
    if (i === 4) delete proto.b;
    out += [o.a, o.b, o.c.i, o.seen].join("/") + " ";
  }
  return out + t;
}
print(addProps(6, {}));
function addTo(objs: any[], n: i32): string {
  let out = "";
  for (let r: i32 = 0; r < n; r++) {
    for (let i: i32 = 0; i < objs.length; i++) {
      const o = objs[i];
      try {
        o.added = r;
        out += o.added + " ";
      } catch (e: any) {
        out += e.name + " ";
      }
    }
  }
  return out;
}
const fresh = () => ({ q: 1 });
const sealed = Object.preventExtensions({ q: 1 });
const frozen = Object.freeze({ q: 1 });
print(addTo([fresh(), fresh(), sealed, frozen, fresh()], 2));
