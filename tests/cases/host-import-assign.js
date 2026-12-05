// @error: const
// An imported binding is a constant: assigning it is a compile error.
import { mul } from "host:test";
mul = null;
