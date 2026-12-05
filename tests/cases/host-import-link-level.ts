// @env: TSUN_HOST=1
// @engine: a program that does not link runs nothing; node has no bridges
// @uncaught: test: level 3 needed, the host has 2
// A bridge's level below the one the program needs (`type Level = 3`; tsun-dev's `test` is at 2).
declare module "host:test" {
  type Level = 3;
  function mul(a: f64, b: f64): f64;
}
import { mul } from "host:test";
print("ran", mul(2, 3));
