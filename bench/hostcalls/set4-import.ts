// The host's set4 imported from its bridge (docs/host-imports.md) with its signature declared:
// a typed call (`CallI`), the numbers unboxed in compiled code. tsundere only.
declare module "host:bench" {
  function set4(id: u32, x: f32, y: f32, z: f32): void;
  function sum(): f64;
}
import { set4, sum } from "host:bench";

function loop(n: i32): void {
  for (let i: i32 = 0; i < n; i++) set4(i, i * 0.5, 1.5, 2.5);
}

function main() {
  loop(10000000);
  return sum();
}
