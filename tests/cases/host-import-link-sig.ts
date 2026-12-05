// @env: TSUN_HOST=1
// @engine: a program that does not link runs nothing; node has no bridges
// @uncaught: test.sum4: declared (u32, f64, f32, f32) -> f64, the host has (u32, f32, f32, f32) -> f64
// A declared signature the host's function does not have (an `f64` where the host takes an
// `f32`: what an unboxed call depends on).
declare module "host:test" {
  function sum4(id: u32, x: f64, y: f32, z: f32): f64;
}
import { sum4 } from "host:test";
print("ran", sum4(1, 2, 3, 4));
