// A class's layout (docs/objects.md, "Class layouts"): an instance has its class's fields from
// its `new`, and a program that does not look at an instance before its constructor is done sees
// what JS shows: a setter, a getter or a default up the prototype chain is still what an
// assignment and a read reach, also when the prototype gets one later; every class of a chain
// gives its fields; an instance is changed afterwards as any object is.
class Base {
  id = 1;
  name: string;
  constructor(name: string) {
    this.name = name;
    this.count = 5;
  }
  _count = 0;
  set count(v: number) { this._count = v * 2; }
  get count() { return this._count; }
}
class Child extends Base {
  extra = "x";
  tags: string[] = [];
  constructor() {
    super("child");
    this.level = 3;
  }
  level: number;
}
class Leaf extends Child {
  leaf = true;
}
for (let k = 0; k < 3; k++) {
  const b = new Base("b"), c = new Child(), l = new Leaf();
  console.log(JSON.stringify(b), JSON.stringify(c), JSON.stringify(l));
  console.log(b.count, c.count, l.count, Object.keys(l).join(), Object.hasOwn(l, "count"), l instanceof Base);
}
// A default on the prototype, read by the constructor.
class Defaults { constructor() { this.seen = this.speed; this.speed = 9; } seen: number; speed: number; }
(Defaults.prototype as any).speed = 4;
const d = new Defaults();
console.log(d.seen, d.speed, Object.keys(d).join());
// A setter the prototype gets after instances were made.
class Later { v: number; constructor() { this.v = 1; } }
console.log(JSON.stringify(new Later()), JSON.stringify(new Later()));
const hits: number[] = [];
Object.defineProperty(Later.prototype, "v", { set(x: number) { hits.push(x); }, get() { return -1; }, configurable: true });
const l2 = new Later();
console.log(JSON.stringify(l2), l2.v, hits.join(), Object.hasOwn(l2, "v"));
delete (Later.prototype as any).v;
console.log(JSON.stringify(new Later()), hits.join());
// An instance changed afterwards.
const c2 = new Child() as any;
c2.more = 1; delete c2.extra; c2.id = "s";
console.log(JSON.stringify(c2), Object.keys(c2).join());
Object.freeze(c2);
console.log(Object.isFrozen(c2), JSON.stringify(new Child()));
// A class that redeclares a field of its parent, a field under a computed name, many fields.
class Again extends Base { id = 7; ["dyn" + 1] = 2; after = 3; constructor() { super("again"); } }
console.log(JSON.stringify(new Again()), Object.keys(new Again()).join());
class Wide { a0 = 0; a1 = 1; a2 = 2; a3 = 3; a4 = 4; a5 = 5; a6 = 6; a7 = 7; a8 = 8; a9 = 9; b0 = 0; b1 = 1; b2 = 2; b3 = 3; b4 = 4; b5 = 5; b6 = 6; b7 = 7; b8 = 8; b9 = 9; c0 = 0; c1 = 1; c2 = 2; c3 = 3; c4 = 4; c5 = 5; c6 = 6; c7 = 7; c8 = 8; c9 = 9; d0 = 0; d1 = 1; d2 = 2; d3 = 3; d4 = 4; }
console.log(Object.keys(new Wide()).length, new Wide().d4, new Wide().a0);
// Another new target, and a constructor that returns another object.
class Plain { p = 1; }
class Other { o = 2; }
const r = Reflect.construct(Plain, [], Other) as any;
console.log(JSON.stringify(r), Object.getPrototypeOf(r) === Other.prototype);
class Gives { g = 1; constructor() { return { other: true } as any; } }
class Takes extends Gives { t = 2; }
console.log(JSON.stringify(new Gives()), JSON.stringify(new Takes()));
