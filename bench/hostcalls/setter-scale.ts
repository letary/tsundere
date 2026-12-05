// A typed setter called from a loop that declares nothing: the shape of a 3D SDK's
// `node.scale = s` (its `set scale` reads `this.id` as an `i32`, tests `typeof v`, and calls the
// host's `setScale(id, x, y, z)`, an import here: `set4`). The setter is a getter / setter pair
// up the prototype chain, which the property instruction enters as a frame (interpreted) or as a
// call (compiled code). tsundere only.
declare module "host:bench" {
  function set4(id: u32, x: f32, y: f32, z: f32): void;
  function sum(): f64;
}
import { set4, sum } from "host:bench";

const cx = (v: any): number => v.x ?? v[0];
const cy = (v: any): number => v.y ?? v[1];
const cz = (v: any): number => v.z ?? v[2];

class Node {
  id: number;
  constructor(id: number) {
    this.id = id;
  }
  set scale(v: any) {
    const id: i32 = i32(this.id);
    if (typeof v === "number") {
      const s: f64 = f64(v);
      set4(id, s, s, s);
    } else {
      const x: f64 = f64(cx(v)), y: f64 = f64(cy(v)), z: f64 = f64(cz(v));
      set4(id, x, y, z);
    }
  }
}

function main() {
  const nodes: Node[] = [];
  for (let i = 0; i < 1024; i++) nodes.push(new Node(i));
  for (let i = 0; i < 10000000; i++) nodes[i & 1023].scale = 1.5;
  return sum();
}
