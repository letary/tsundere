// The host's getMatrix imported from its bridge with its signature declared. A typed array
// argument makes it no typed call: the plain call of the import's slot, with the function known
// to compiled code (docs/host-imports.md, "Calls"). tsundere only.
declare module "host:bench" {
  function getMatrix(id: u32, out: Float32Array): void;
}
import { getMatrix } from "host:bench";

function loop(n: i32, out: Float32Array): void {
  for (let i: i32 = 0; i < n; i++) getMatrix(i, out);
}

function main() {
  const out: Float32Array = new Float32Array(16);
  loop(10000000, out);
  let s: f64 = 0;
  for (let k: i32 = 0; k < 16; k++) s += out[k];
  return s;
}
