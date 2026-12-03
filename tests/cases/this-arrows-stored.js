// Arrows that keep `this` alive: stored on the object (a method made in the constructor, an arrow
// field), called after the method that made them returned.
// an arrow that assigns through `this`, called after the constructor returned
function Counter() {
  this.n = 0;
  this.bump = () => {
    this.n++;
    return this.n;
  };
}
const c = new Counter();
const bump = c.bump;
bump();
bump();
print(c.n, bump());

// arrows in class fields: each instance's own `this`
class Btn {
  label = "btn";
  onClick = () => "clicked " + this.label;
  constructor(label) {
    this.label = label;
  }
}
const b1 = new Btn("one");
const b2 = new Btn("two");
const handlers = [b1.onClick, b2.onClick];
print(handlers[0](), handlers[1]());

class Base {
  constructor(a) {
    this.args = a;
  }
}
// arrows in a derived constructor see its `this` once super() has run
class Arrowed extends Base {
  constructor() {
    super("x");
    const get = () => this.args;
    this.read = get;
  }
}
print(new Arrowed().read());

