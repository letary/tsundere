// test262, the conformance suite of ECMAScript, against this engine:
//
//   bun tests/test262.ts <test262 checkout> [--filter <text in the path>] [--only <file>]
//                        [--jobs 8] [--timeout 5000] [--out <file>] [--by 2]
//
// Each test of `test/language` and `test/built-ins` is run as its own process: the harness files
// it asks for, then the test, as INTERPRETING.md says (a negative test must fail the way it
// names; an async one must print the completion line). A test for both modes runs once, in the
// mode its text is in (sloppy); `onlyStrict` ones get the directive.
//
// The SCOPE is fixed here, so that the percentage is of what the engine means to do and moves only
// with the engine: a test outside it is not run and counts as skipped, with the reason. Outside:
// modules (a bundler links the program), the features of `OUT_OF_SCOPE` (not in the SDK's
// contract, or not in the language yet), sloppy mode (`noStrict` tests: every program the engine
// runs is strict) and code made from text at run time (`eval`, `Function(text)`: the engine runs
// what a compiler made ahead). `outside` is the one place that decides.
//
// The engine is the `mem-limit` build (`cargo build -j 8 --release -p tsun-dev --features mem-limit
// --target-dir target/limit`; with TSUN_CARGO_PROFILE=<name>, that cargo profile's build of it in
// the same directory), run with `TSUN_MAX_MB`: these are programs nobody vetted, many at a time,
// and one that allocates without bound must end, not take the machine with it.
//
// `bun tests/test262-diff.ts <before> <after>` compares two `--out` files test for test.
// `--only <file>` runs the tests the file lists, a path (as `--out` writes it) per line, or an
// `--out` file's (tests/check.sh runs again, alone, the tests whose outcome changed under load).
//
// What comes out: a table by folder (`--by`: how many path parts make a row), and with `--out`
// one line per test, `<outcome>\t<path>\t<first line of what it said>`. An outcome is `pass`,
// `fail`, `unsupported` (the engine said the form is not supported: a compile error that names
// it, or an error it threw that says so and nothing caught), `timeout` or `memory`.

import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const args = process.argv.slice(2);
const opt = (name: string, fallback: string) => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : fallback;
};
const suite = args.find((a, i) => !a.startsWith("--") && !(i > 0 && args[i - 1].startsWith("--")));
if (!suite) throw new Error("usage: bun tests/test262.ts <test262 checkout> [--filter text] [--only file] [--jobs n] [--timeout ms] [--out file] [--by n]");
const filter = opt("--filter", "");
const only = opt("--only", "");
const jobs = Number(opt("--jobs", "8"));
const timeout = Number(opt("--timeout", "5000"));
const out = opt("--out", "");
const by = Number(opt("--by", "2"));
const profile = process.env.TSUN_CARGO_PROFILE || "release";
const exe = join(root, "target/limit", profile, process.platform === "win32" ? "tsun-dev.exe" : "tsun-dev");
if (!existsSync(exe)) {
  const flag = profile === "release" ? "--release" : `--profile ${profile}`;
  throw new Error(`no ${exe}: cargo build -j 8 ${flag} -p tsun-dev --features mem-limit --target-dir target/limit`);
}

const harness = (name: string) => readFileSync(join(suite, "harness", name), "utf8");
const cache = new Map<string, string>();
const include = (name: string) => {
  let text = cache.get(name);
  if (text === undefined) cache.set(name, (text = harness(name)));
  return text;
};

function files(dir: string, into: string[]) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) files(path, into);
    else if (name.endsWith(".js") && !name.includes("_FIXTURE")) into.push(path);
  }
}

type Meta = { includes: string[]; flags: string[]; features: string[]; negative?: { phase: string; type: string } };

/** Features the engine does not mean to have for now: their tests are not run, so that the
 *  table is about what it does mean to have. Modules and dynamic import (a bundler links the
 *  program), `Temporal` (not in the SDK's contract), shared memory (`Atomics` too, on any typed
 *  array), realms, the proposals not in the language yet. BigInt is in, with its typed arrays. */
const OUT_OF_SCOPE = new Set([
  "Temporal", "dynamic-import", "import-defer", "import-attributes", "import-text", "import-bytes", "json-modules", "source-phase-imports",
  "source-phase-imports-module-source", "top-level-await", "SharedArrayBuffer", "Atomics", "Atomics.waitAsync", "Atomics.pause", "ShadowRealm",
  "cross-realm", "tail-call-optimization", "decorators", "explicit-resource-management", "IsHTMLDDA", "caller", "host-gc-required",
  "FinalizationRegistry", "FinalizationRegistry.prototype.cleanupSome", "Intl-enumeration", "nonextensible-applies-to-private", "immutable-arraybuffer",
  "resizable-arraybuffer", "arraybuffer-transfer", "Array.fromAsync", "uint8array-base64", "Float16Array", "regexp-duplicate-named-groups",
  "RegExp.escape", "Math.sumPrecise", "Error.isError", "upsert", "iterator-sequencing", "joint-iteration", "iterator-includes", "iterator-chunking", "Iterator.prototype.join", "await-dictionary", "canonical-tz", "legacy-regexp",
  "__proto__", "__getter__", "__setter__",
]);

/** Why a test is outside the engine's scope, or null for one it means to pass. The rules are of
 *  the test (its flags, its features, its text), never of what the engine did with it. */
function outside(path: string, m: Meta, source: string): string | null {
  if (m.flags.includes("module")) return "a module";
  const feature = m.features.find((f) => OUT_OF_SCOPE.has(f));
  if (feature) return "out of scope: " + feature;
  if (m.flags.includes("noStrict")) return "out of scope: sloppy mode";
  // Code from text: the folder of eval's own tests, a call of `eval` or of the host's
  // `evalScript`, a function made by `Function(...)` / `new Function(...)`.
  if (path.includes("/eval-code/") || /\beval\s*\(|\bevalScript\s*\(|\bFunction\s*\(/.test(body(source))) return "out of scope: code from text";
  return null;
}

/** A test's text without its comments (the front matter says `eval(` of tests that have none). */
function body(source: string): string {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
}

/** The few keys of the front matter the runner needs; the YAML there is this simple. */
function meta(source: string): Meta {
  const m = /\/\*---([\s\S]*?)---\*\//.exec(source);
  const text = m ? m[1] : "";
  const list = (key: string) => {
    const inline = new RegExp(`^\\s*${key}:\\s*\\[([^\\]]*)\\]`, "m").exec(text);
    if (inline) return inline[1].split(",").map((s) => s.trim()).filter(Boolean);
    const block = new RegExp(`^\\s*${key}:\\s*\\n((?:\\s+-\\s+.*\\n?)+)`, "m").exec(text);
    return block ? block[1].split("\n").map((s) => s.replace(/^\s*-\s*/, "").trim()).filter(Boolean) : [];
  };
  const negative = /^\s*negative:\s*\n((?:\s+.*\n?)+?)(?=^\S|\Z)/m.exec(text + "\nend:");
  let neg;
  if (/^\s*negative:/m.test(text)) {
    const phase = /phase:\s*(\w+)/.exec(text)?.[1] ?? "";
    const type = /type:\s*(\w+)/.exec(text)?.[1] ?? "";
    neg = { phase, type };
  }
  void negative;
  return { includes: list("includes"), flags: list("flags"), features: list("features"), negative: neg };
}

const tmp = join(tmpdir(), "tsun-test262-" + Bun.hash(root).toString(36));
mkdirSync(tmp, { recursive: true });

type Outcome = "pass" | "fail" | "unsupported" | "timeout" | "memory" | "skipped";

async function run(path: string, slot: number): Promise<[Outcome, string]> {
  const source = readFileSync(path, "utf8");
  const m = meta(source);
  const out = outside(relative(suite!, path).replaceAll("\\", "/"), m, source);
  if (out) return ["skipped", out];
  const async_ = m.flags.includes("async");
  let text = source;
  if (!m.flags.includes("raw")) {
    const parts = [include("assert.js"), include("sta.js")];
    // `asyncTest` looks for `$DONE` on the global object, where a script's function declaration
    // would put it; a declaration here is a binding of the program's only.
    if (async_) parts.push(include("doneprintHandle.js"), "globalThis.$DONE = $DONE;");
    for (const name of m.includes) parts.push(include(name));
    text = (m.flags.includes("onlyStrict") ? '"use strict";\n' : "") + parts.join("\n") + "\n" + source;
  }
  const file = join(tmp, `t${slot}.js`);
  writeFileSync(file, text);
  const proc = Bun.spawn([exe, "run", file], { stdout: "pipe", stderr: "pipe", env: { ...process.env, TSUN_MAX_MB: "512" } });
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    proc.kill();
  }, timeout);
  const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  clearTimeout(timer);
  const said = (stderr.trim().split("\n")[0] ?? "").replace(file, "<test>").slice(0, 200);
  if (timedOut) return ["timeout", ""];
  if (code === 3 && stderr.includes("over the memory limit")) return ["memory", ""];
  const compileError = code !== 0 && stderr.startsWith("tsun: ");
  const unsupported = /not supported|unsupported/.test(stderr);
  if (m.negative) {
    // An early error is a compile error here; it carries no type.
    if (m.negative.phase === "parse" || m.negative.phase === "resolution") {
      if (compileError && !unsupported) return ["pass", ""];
      return [unsupported ? "unsupported" : "fail", code === 0 ? "it ran, where a " + m.negative.type + " was due before running" : said];
    }
    if (stderr.startsWith("Uncaught " + m.negative.type)) return ["pass", ""];
    return [unsupported ? "unsupported" : "fail", code === 0 ? "it ended well, where a " + m.negative.type + " was due" : said];
  }
  if (code === 0 && (!async_ || stdout.includes("Test262:AsyncTestComplete"))) return ["pass", ""];
  if (unsupported) return ["unsupported", said];
  if (code === 0) return ["fail", (stdout.trim().split("\n").pop() ?? "").slice(0, 200) || "no completion line"];
  return ["fail", said];
}

const all: string[] = [];
for (const top of ["language", "built-ins"]) files(join(suite, "test", top), all);
const listed = only
  ? new Set(readFileSync(only, "utf8").split("\n").map((l) => (l.includes("\t") ? l.split("\t")[1] : l).trim()).filter(Boolean))
  : undefined;
const tests = all
  .map((p) => relative(join(suite, "test"), p).replaceAll("\\", "/"))
  .filter((p) => p.includes(filter) && (!listed || listed.has(p)))
  .sort();
console.log(`${tests.length} tests, ${jobs} at a time`);

const results: [string, Outcome, string][] = new Array(tests.length);
let next = 0;
let done = 0;
const started = Date.now();
await Promise.all(
  Array.from({ length: jobs }, async (_, slot) => {
    for (;;) {
      const i = next++;
      if (i >= tests.length) return;
      const [outcome, said] = await run(join(suite, "test", tests[i]), slot);
      results[i] = [tests[i], outcome, said];
      if (++done % 2000 === 0) console.error(`  ${done} / ${tests.length}  (${((Date.now() - started) / 1000).toFixed(0)} s)`);
    }
  }),
);

const rows = new Map<string, Record<Outcome, number>>();
const blank = (): Record<Outcome, number> => ({ pass: 0, fail: 0, unsupported: 0, timeout: 0, memory: 0, skipped: 0 });
const total = blank();
for (const [path, outcome] of results) {
  const key = path.split("/").slice(0, by).join("/");
  const row = rows.get(key) ?? blank();
  row[outcome]++;
  total[outcome]++;
  rows.set(key, row);
}
const pad = (s: string | number, n: number) => String(s).padStart(n);
console.log(`\n${"folder".padEnd(44)}${pad("pass", 7)}${pad("fail", 7)}${pad("unsup", 7)}${pad("t/o", 5)}${pad("mem", 5)}${pad("skip", 6)}${pad("of run", 8)}`);
const line = (name: string, r: Record<Outcome, number>) => {
  const ran = r.pass + r.fail + r.unsupported + r.timeout + r.memory;
  const share = ran ? ((100 * r.pass) / ran).toFixed(1) + "%" : "-";
  console.log(`${name.padEnd(44)}${pad(r.pass, 7)}${pad(r.fail, 7)}${pad(r.unsupported, 7)}${pad(r.timeout, 5)}${pad(r.memory, 5)}${pad(r.skipped, 6)}${pad(share, 8)}`);
};
for (const [name, r] of [...rows].sort()) line(name, r);
line("total", total);
console.log(`${((Date.now() - started) / 1000).toFixed(0)} s`);
if (out) {
  writeFileSync(out, results.map(([path, outcome, said]) => `${outcome}\t${path}\t${said}`).join("\n") + "\n");
  console.log(`wrote ${out}`);
}
