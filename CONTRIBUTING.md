# Working on the engine

The crates and their roles are in
[docs/embedding.md](https://github.com/letary/tsundere/blob/main/docs/embedding.md) ("Crates").
The repository's own tool for its tests and benchmarks is `tsun-dev` (`crates/dev`, published
nowhere): `tsun-dev run app.ts`, `tsun-dev compile app.js -o app.tsb`, `tsun-dev dis <file>`,
`tsun-dev verify <file>`.

```
cargo build --release                    # target/release/tsun-dev
cargo test
bun tests/run.ts                         # the test net: every case on every executor
bun tests/test262.ts ../test262          # test262, a checkout of it beside the repo
bun tests/capi.ts                        # the C API from C
bun bench/run.ts                         # the benchmarks, against QuickJS and others
```

The other builds the scripts look for (the test net's executors, which `tests/run.ts` lists and
skips when their binary is missing; test262's; the fuzzer's):

```
cargo build --release -p tsun-dev --features loop-dispatch  --target-dir target/loop
cargo build --release -p tsun-dev --features stats          --target-dir target/stats
cargo build --release -p tsun-dev --features dere           --target-dir target/jit
cargo build --release -p tsun-dev --features dere,stats     --target-dir target/jit-stats
cargo build --release -p tsun-dev --features mem-limit      --target-dir target/limit   # test262
cargo build --release -p tsun-dev --features mem-limit,fuzz --target-dir target/fuzz    # bun tests/verify-fuzz.ts
```

The toolchain is the pinned nightly of `rust-toolchain.toml`. One cargo command at a time in a
target directory (`tests/check.sh` runs its builds at once, each in its own).

| Name | What it is |
|---|---|
| `tsun-dev` | The repository's command line for its tests and benchmarks. |
| `tsun` | The engine's short prefix: the C API's functions (`tsun_eval`; the header is `tsundere.h`), the environment variables (`TSUN_VERIFY=1`), the messages (`tsun: ...`). |
| `dere` | The cargo feature that links the Cranelift JIT for typed functions; `TSUN_DERE=0` switches it off at run time. |
| `.tsb` | A bytecode file. The extension is a convention: a file is known by its first bytes (`\0tsu`). |
| `tsundere-vm` | The library (`crates/vm`). Behind it: `tsundere-core` (values, objects, the interpreter, the file, the verifier), `-compiler`, `-builtins`, `-regexp`, `-jit`. |
| `tsundere-capi` | The C API (`crates/capi`, `include/tsundere.h`): a static library or a DLL for a host that is not written in Rust, built from a checkout (`cargo build --release -p tsundere-capi`; `--features dere` links the JIT). |

`TSUN_ATTITUDE=1` makes a refused bytecode file hear what the engine thinks of it. The plain
message still follows.

## Checking a change

`tests/check.sh` builds what a level needs and runs its checks, a line per step in the summary and
each step's output in `target/check/`; it exits with 1 when any step failed.

```
tests/check.sh quick                                  # while working
tests/check.sh accept --t262-base <file> [--fuzz]     # before a branch is merged
tests/check.sh release --t262-base <file>             # before commits are handed over for a push
```

| Level | When | What | From nothing | After a one-line edit of crates/core |
|---|---|---|---|---|
| `quick` | while working | the default and `dere` builds; the net on the 11 executors they give | 1.5 min | 25–40 s |
| `accept` | before a branch is merged | the six builds and test262's at once; then, at once: the net on all 17 executors, `cargo test` (and tsundere-vm's with `dere`), `tests/capi.ts`, test262; `--fuzz`: a sample of the fuzzer, every 8th change the verifier accepts | 5.5 min | 1.5–2.5 min, 3 min with `--fuzz` |
| `release` | before a push; after a change of the verifier or of the file's format | all of accept in the release profile, the whole fuzzer, then the benchmarks alone | 57 min | 57 min |

The times are of a 24-thread machine (Ryzen 9 9900X, Windows). The same checks one after another
in the release profile take 22–24 minutes for accept's part, the fuzzer 53 more. In `release` the
fuzzer is 54 of the 57 minutes; everything else runs beside it.

`quick` and `accept` build in the `check-fast` profile (Cargo.toml): the release profile's
settings (opt-level 3, `panic = "abort"`, no debug assertions) without the whole-program LTO, in
16 codegen units, built incrementally. The net gives the same results on it as on the release
builds, at the same speed; the builds are under `target/.../check-fast/`, and the scripts of
`tests/` take them with `TSUN_CARGO_PROFILE=check-fast`. What only `release` sees: the release
builds themselves (what LTO across the crates does to the code), the fuzzer's other 7 of 8
accepted changes, and the benchmarks.

The test262 baseline is a result file of an earlier run: `target/check/t262.txt`, which accept
and release leave, or `bun tests/test262.ts ../test262 --out <file>` on the main branch. A test
whose outcome differs is run again alone once the other steps are done (under their load a test
can reach the time limit), and the check fails when it still differs. Without a baseline the step
reports the totals. `bun tests/test262-diff.ts <before> <after>` compares two result files.

## Releasing

`bash scripts/release.sh [version] [--dry-run]` publishes the six crates to crates.io, each after
the ones it depends on, from a clean `main` that GitHub has: it runs the quick check (`--full`:
the acceptance instead; `--no-check`: none), builds every crate from the archive crates.io will
get, publishes, then tags the commit (`v0.1.0`) and pushes the tag. It compiles on half the
machine's threads (`--jobs N` for another count). `--dry-run` does all the checks and publishes
nothing. A version is published once;
a change of the bytecode file's format is the next minor version (the README, "Versions").
