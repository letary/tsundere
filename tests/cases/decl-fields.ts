// @jit: reads, writes, chain, args, holder
// A declared field of any kind read or written off a receiver predicted an instance of its class
// (docs/language.md, "Declared fields"): `GetFieldD` / `SetFieldD` (crates/core/src/interp/fields.rs),
// in every context: alone, an argument, a call's receiver, a chain of three, an element of a class
// array, a getter's result, a return, a test, a literal's element, generic arithmetic and
// comparison, a template; writes plain, compound, `++`, logical. Then every kind of receiver that
// is not what the declaration says, each giving the untyped text's result: a plain object, a
// subclass, a sibling class with the same names in another order, null and undefined (the same
// TypeError), a primitive, a proxy, a field made an accessor, deleted, redefined read-only, a
// property added, another prototype, a frozen instance.
type f64 = number;

class Vec3 {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}
class Body {
  pos: Vec3 = new Vec3(1, 2, 3);
  name: string = "body";
  mass: number = 2;
  tags: string[] = ["a"];
  update(dt: number): number {
    return this.mass * dt;
  }
}
class Holder {
  body: Body = new Body();
  items: Body[] = [new Body(), new Body()];
  label = "holder";
  count: number = 0;
  flag: boolean | null = null;
  get first(): Body {
    return this.items[0];
  }
}

function show(...xs: unknown[]): string {
  return xs.map((x) => (typeof x === "object" && x !== null ? JSON.stringify(x) : String(x))).join(" ");
}

function reads(h: Holder): string {
  const lone = h.label;
  const sum = h.count + h.body.mass * 2;
  const cmp = h.body.mass < h.count;
  const lit = [h.label, h.body.name, h.items.length];
  const obj = { n: h.body.name, m: h.body.mass };
  let test = "no";
  if (h.flag) test = "yes";
  const tpl = `${h.body.name}:${h.body.pos.x}`;
  return show(lone, sum, cmp, lit, obj, test, tpl, h.first.mass, h.body.update(3));
}
function writes(h: Holder, k: number): string {
  h.label = "w" + k;
  h.count += k;
  h.count++;
  h.flag ??= true;
  h.body.mass = k;
  h.body.pos.x = k * 1.5;
  h.body.tags = ["t" + k];
  return show(h.label, h.count, h.flag, h.body.mass, h.body.pos.x, h.body.tags);
}
function chain(h: Holder): number {
  return h.body.pos.x + h.body.pos.y + h.items[1].pos.z;
}
function take(a: unknown, b: unknown, c: unknown): string {
  return show(a, b, c);
}
function args(h: Holder): string {
  return take(h.label, h.body, h.items[0].name);
}
function holder(h: Holder): Body {
  return h.body;
}

function run(label: string, h: Holder): void {
  for (const f of [reads, (x: Holder) => writes(x, 4), chain, args, (x: Holder) => holder(x)?.name]) {
    let r: string;
    try {
      r = String(f(h));
    } catch (e) {
      r = (e as Error).constructor.name + ": " + (e as Error).message;
    }
    print(label, r);
  }
}

run("instance", new Holder());
run("again", new Holder());

class Special extends Holder {
  extra = 1;
}
const sp = new Special();
run("subclass", sp);

class Sibling {
  count: number = 5;
  label = "sibling";
  items: Body[] = [new Body(), new Body()];
  flag: boolean | null = false;
  body: Body = new Body();
  get first(): Body {
    return this.items[1];
  }
}
run("sibling", new Sibling() as unknown as Holder);

// (Its fields declared `number` hold numbers: a string there, added, is the number hints' own
// deviation, docs/language.md, "Number hints".)
const plain = {
  body: { pos: { x: 10, y: 20, z: 30 }, name: 7, mass: 3, tags: [], update: (d: number) => d * 100 },
  items: [{ name: "i0", pos: { z: 1 } }, { name: "i1", pos: { z: 2 }, mass: 9 }],
  label: 42,
  count: 7,
  flag: 0,
  first: { mass: "fm" },
};
run("plain", plain as unknown as Holder);
run("null", null as unknown as Holder);
run("undefined", undefined as unknown as Holder);
run("number", 12 as unknown as Holder);
run("string", "str" as unknown as Holder);

const target = new Holder();
const proxied = new Proxy(target, {
  get(t, k, r) {
    return k === "label" ? "trapped" : Reflect.get(t, k, r);
  },
});
run("proxy", proxied as unknown as Holder);

const accessor = new Holder();
let seen = 0;
Object.defineProperty(accessor, "label", {
  get() {
    seen++;
    return "getter" + seen;
  },
  set(v) {
    seen += 100;
  },
  configurable: true,
});
run("accessor", accessor);
print("accessor seen", seen);

const deleted = new Holder();
delete (deleted as any).label;
run("deleted", deleted);

const readonly = new Holder();
Object.defineProperty(readonly, "label", { value: "fixed", writable: false });
run("readonly", readonly);

const added = new Holder();
(added as any).more = 1;
run("added", added);

const reproto = new Holder();
Object.setPrototypeOf(reproto, { get first() { return { mass: "proto" }; } });
run("reproto", reproto);

const frozen = Object.freeze(new Holder());
run("frozen", frozen);

// A subclass whose own accessor stands where its base declares a field.
class Shadow extends Holder {
  get label(): string {
    return "shadow";
  }
  set label(v: string) {}
}
run("shadow", new Shadow());

// The same sites after all of it: an instance as declared again.
run("last", new Holder());
