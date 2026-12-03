// Real bundles against node: `bun tests/bundles/run.ts <dir of */app.js> [--limit N]`.
//
// Each bundle is run after `host-stub.js`, which puts a stand-in for the host's globals on
// `globalThis` (a proxy that answers every read and call with itself), once by this engine and
// once by node, and the two outcomes are compared: the first line of the uncaught error, or
// nothing. A bundle does not get far without its real host; the point is that both engines get
// equally far.
//
// Every run is under a time limit: a bundle with a stand-in host can loop.

import { mkdirSync, readFileSync, readdirSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";

const root = resolve(import.meta.dir, "../..");
const args = process.argv.slice(2);
const dir = args.find((a) => !a.startsWith("--"));
if (!dir) throw new Error("usage: bun tests/bundles/run.ts <dir of */app.js> [--limit N]");
const limitAt = args.indexOf("--limit");
const limit = limitAt >= 0 ? Number(args[limitAt + 1]) : Infinity;
const tmp = join(tmpdir(), "tsun-bundles-" + Bun.hash(root).toString(36));
mkdirSync(tmp, { recursive: true });

const stub = readFileSync(join(import.meta.dir, "host-stub.js"), "utf8");
const tsun = join(root, "target/release/tsun-dev.exe");

const outcome = (cmd: string, argv: string[]) => {
  const r = spawnSync(cmd, argv, { encoding: "utf8", timeout: 20000 });
  if (r.error) return "timeout";
  const line = (r.stderr || "").split("\n").find((l) => /^(Uncaught )?[A-Za-z]*Error|^tsun: /.test(l)) ?? "";
  return line.replace(/^Uncaught /, "").slice(0, 100);
};

let same = 0;
const different = new Map<string, number>();
const bundles = readdirSync(dir).filter((d) => existsSync(join(dir, d, "app.js")));
for (const d of bundles.slice(0, limit)) {
  const file = join(tmp, "bundle.mjs");
  writeFileSync(file, stub + readFileSync(join(dir, d, "app.js"), "utf8"));
  const [ours, theirs] = [outcome(tsun, ["run", file]), outcome("node", [file])];
  if (ours === theirs) same++;
  else different.set(`tsun: ${ours || "(ends)"} | node: ${theirs || "(ends)"}`, (different.get(`tsun: ${ours || "(ends)"} | node: ${theirs || "(ends)"}`) ?? 0) + 1);
}
console.log(`${same} of ${Math.min(limit, bundles.length)} bundles end as in node`);
for (const [what, n] of [...different].sort((a, b) => b[1] - a[1])) console.log(`${String(n).padStart(5)}  ${what}`);
