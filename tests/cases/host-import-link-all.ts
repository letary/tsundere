// @env: TSUN_HOST=1
// @engine: a program that does not link runs nothing; node has no bridges
// @uncaught: the program does not link to its host:
// Every problem of one load in one error: a level, a bridge the host lacks, a signature, a
// function the host lacks (the Rust tests check the whole list).
declare module "host:test" {
  type Level = 9;
  function mul(a: f32, b: f64): f64;
  function nothere(): void;
}
declare module "host:gpu" {
  type Level = 1;
}
import { mul, nothere } from "host:test";
print("ran", mul, nothere);
