// @env: TSUN_HOST=1
// @engine: a program that does not link runs nothing; node has no bridges
// @uncaught: gpu.draw: the host has no such function
// An import of a bridge the host has not at all.
import { draw } from "host:gpu";
print("ran", draw);
