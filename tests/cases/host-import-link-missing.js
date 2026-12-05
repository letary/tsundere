// @env: TSUN_HOST=1
// @engine: a program that does not link runs nothing; node has no bridges
// @uncaught: test.nothere: the host has no such function
// A required import the host's bridge lacks: the program does not run (nothing is printed), and
// the error names the function.
import { sum4, nothere } from "host:test";
print("ran", sum4(1, 2, 3, 4), nothere);
