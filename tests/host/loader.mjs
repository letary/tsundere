// The node side of the cases that import a host's functions (`import { sum4 } from "host:test"`,
// tests/cases/host-import-*): `--import` this before a case under `--bless` (tests/run.ts does) and
// `host:<bridge>` resolves to the model of that bridge here, `<bridge>.mjs`: JS functions that
// compute what tsun-dev's (`TSUN_HOST=1`, crates/dev/src/main.rs) compute.
import { register } from "node:module";

register("./hooks.mjs", import.meta.url);
