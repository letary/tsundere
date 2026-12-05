// `node.position = v` of the same SDK: a typed setter whose three components are read by small
// helpers that declare nothing (`cx(v)`: `v.x ?? v[0]`), then the host's `setPosition(id, x, y,
// z)` (`set4`), called from a loop that declares nothing. tsundere only.
declare module "host:bench" {
  function set4(id: u32, x: f32, y: f32, z: f32): void;
  function sum(): f64;
}
import { set4, sum } from "host:bench";

const cx = (v: any): number => v.x ?? v[0];
const cy = (v: any): number => v.y ?? v[1];
const cz = (v: any): number => v.z ?? v[2];

class Vec3 {
  x: number;
  y: number;
  z: number;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}

class Node {
  id: number;
  _xf: number;
  constructor(id: number) {
    this.id = id;
    this._xf = 0;
  }
  set position(v: any) {
    const x: f64 = f64(cx(v)), y: f64 = f64(cy(v)), z: f64 = f64(cz(v));
    if (this._xf) set4(0, x, y, z);
    else set4(i32(this.id), x, y, z);
  }
}

function main() {
  const nodes: Node[] = [];
  for (let i = 0; i < 1024; i++) nodes.push(new Node(i));
  const p = new Vec3(1, 2, 3);
  for (let i = 0; i < 10000000; i++) nodes[i & 1023].position = p;
  return sum();
}
