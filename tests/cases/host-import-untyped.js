// @env: TSUN_HOST=1
// Host imports in JavaScript: no declaration, so every import is required and untyped, and every
// call is the plain call of its slot (`GetMod`, `Call`), the host converting its arguments. Under
// node (--bless) `host:test` is the model tests/host/test.mjs.
import { sum4, mul as times, text, not } from "host:test";
import { count } from "host:test";
print(sum4(1, 2, 3, 4), times(3, "4"), text(-1, 0), not(""), count(), count());
const fs = [sum4, times, text];
for (const f of fs) print(f(5, 6, 7, 8));
let s = 0;
for (let i = 0; i < 100; i++) s += times(i, 0.5);
print(s);
