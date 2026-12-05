// The C API from C: `bun tests/capi.ts` builds the static library (`crates/capi`), compiles
// `crates/capi/tests/host.c` against `include/tsundere.h` with clang, links the two and runs the
// result, which checks itself. `--stats` builds the library with cell counts (its own target
// directory), and the host then also checks that a VM it freed left nothing live; `--dere` builds it
// with the JIT (`target/capi-dere`). What it proves that a Rust test cannot: the header and the
// library agree, and the library links into a program that is not Rust's. The library is built in
// the release profile, or with TSUN_CARGO_PROFILE=<name> in that cargo profile.
//
// The C compiler: `TSUN_CC`, else `clang` on the path, else the clang of Visual Studio's build
// tools (Windows).

import { existsSync, mkdirSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";

const root = resolve(import.meta.dir, "..");
const windows = process.platform === "win32";

function run(cmd: string, args: string[], what: string): string {
  const r = spawnSync(cmd, args, { cwd: root, encoding: "utf8", timeout: 20 * 60_000 });
  if (r.status !== 0) {
    console.error(`${what} failed (${r.status ?? r.signal}):\n${r.stdout}${r.stderr}`);
    process.exit(1);
  }
  return r.stdout + r.stderr;
}

function compiler(): string {
  if (process.env.TSUN_CC) return process.env.TSUN_CC;
  if (spawnSync("clang", ["--version"]).status === 0) return "clang";
  const vs = "C:/Program Files (x86)/Microsoft Visual Studio";
  for (const year of ["2022", "2019"]) {
    for (const edition of ["BuildTools", "Community", "Professional", "Enterprise"]) {
      const p = `${vs}/${year}/${edition}/VC/Tools/Llvm/x64/bin/clang.exe`;
      if (existsSync(p)) return p;
    }
  }
  throw new Error("no C compiler: set TSUN_CC");
}

// The library, and the system libraries a program that links it needs (rustc names them).
const stats = process.argv.includes("--stats");
const dere = process.argv.includes("--dere");
const target = stats ? "target/capi-stats" : dere ? "target/capi-dere" : "target";
const features = [...(stats ? ["stats"] : []), ...(dere ? ["dere"] : [])];
const profile = process.env.TSUN_CARGO_PROFILE || "release";
const built = run(
  "cargo",
  ["rustc", "-j", "8", ...(profile === "release" ? ["--release"] : ["--profile", profile]), "-p", "tsundere-capi", "--lib", "--crate-type", "staticlib", ...(features.length ? ["--features", features.join(","), "--target-dir", target] : []), "--", "--print", "native-static-libs"],
  "cargo",
);
const libs = (built.match(/native-static-libs: (.*)/)?.[1] ?? "").split(/\s+/).filter((l) => l && !l.startsWith("/defaultlib"));
// windows-sys (Cranelift's, with `--dere`) names an import library that cargo finds in the
// `windows_x86_64_msvc` crate for a Rust program; a C linker is given its directory.
const searchDirs: string[] = [];
if (windows && libs.some((l) => /^windows\.\d/.test(l))) {
  const registry = join(process.env.CARGO_HOME ?? join(process.env.USERPROFILE ?? "", ".cargo"), "registry", "src");
  for (const index of existsSync(registry) ? readdirSync(registry) : []) {
    for (const crate of readdirSync(join(registry, index)).filter((c) => c.startsWith("windows_x86_64_msvc-"))) {
      const dir = join(registry, index, crate, "lib");
      if (existsSync(dir)) searchDirs.push(`-L${dir}`);
    }
  }
}
const lib = join(root, target, profile, windows ? "tsundere_capi.lib" : "libtsundere_capi.a");
const out = join(root, "target/capi-test");
mkdirSync(out, { recursive: true });
const exe = join(out, windows ? "host.exe" : "host");
run(
  compiler(),
  [...(windows ? ["--target=x86_64-pc-windows-msvc"] : []), "-std=c11", "-O1", "-Wall", "-Wextra", "-Werror", "-I", join(root, "crates/capi/include"), join(root, "crates/capi/tests/host.c"), lib, ...searchDirs, ...libs.map((l) => (windows ? `-l${l.replace(/\.lib$/, "")}` : l)), "-o", exe],
  "the C compiler",
);
const r = spawnSync(exe, [], { encoding: "utf8", timeout: 60_000 });
process.stdout.write(r.stdout + r.stderr);
if (r.status !== 0) {
  console.error(`the C host failed (${r.status ?? r.signal})`);
  process.exit(1);
}
