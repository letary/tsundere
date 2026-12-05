// @error: import / export is not supported yet
// Any other module specifier stays a compile error: a bundler resolves those first.
import { mul } from "./math.js";
print(mul(1, 2));
