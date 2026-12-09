#!/usr/bin/env bash
# The checks of a change, in three levels (CONTRIBUTING.md, "Checking a change"):
#
#   tests/check.sh quick|accept|release [--t262-base <file>] [--fuzz] [--fuzz-sample N]
#                                       [--fuzz-jobs N] [--no-bench]
#
#   quick    while working: the default and the `dere` builds of tsun-dev in the `check-fast`
#            profile at once, then the net (tests/run.ts) on the 11 executors they give.
#   accept   before a branch is merged: in `check-fast`, the six builds of the net and the bench
#            and test262's `mem-limit` one, all at once; each step starts when its build is done,
#            all of them at once: the net on the 17 executors, `cargo test` (the workspace's, and
#            tsundere-vm's with `dere`), tests/capi.ts, test262 (against `--t262-base` when given).
#            `--fuzz` adds the fuzz build and a sample of the verifier's fuzzer: every 8th change
#            the verifier accepts is run (`--fuzz-sample N`), 12 at a time (`--fuzz-jobs N`).
#   release  before commits are handed over for a push, and after a change of the verifier or of
#            the bytecode file's format: all of accept in the release profile (fat LTO), the
#            whole fuzzer as `bun tests/verify-fuzz.ts` runs it, then the benchmarks
#            (bench/run.ts) alone on the machine (`--no-bench` leaves them out).
#
# `check-fast` (Cargo.toml) is the release profile's settings without its LTO, in 16 codegen
# units, incrementally. Its builds are in the release builds' target directories, under
# `check-fast/` instead of `release/`; the scripts of tests/ take them with
# TSUN_CARGO_PROFILE=check-fast, which this sets.
#
# test262 is ../test262, a checkout beside the repository (TSUN_TEST262=<path> names another).
# A test whose outcome differs from the baseline's is run again alone once the other steps are
# done (under their load a test can reach the time limit); that run's outcome counts. This run's
# results are left in target/check/t262.txt: a baseline for a later run.
#
# It prints a line per step (ok or FAILED, its counts, its seconds) and keeps each step's whole
# output in target/check/<step>.log. It exits with 1 when a step failed (a build, a unit test, a
# case of the net on any executor or an executor missing, a test262 outcome other than the
# baseline's, a fuzzer crash, a benchmark's error or checksum), with 2 for a wrong command line.

set -u

usage() {
  sed -n '2,19s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"
  exit 2
}

level=${1:-}
case $level in quick | accept | release) shift ;; *) usage ;; esac
fuzz=0
[ "$level" = release ] && fuzz=1
fuzz_sample=8
fuzz_jobs=
t262_base=
bench=1
while [ $# -gt 0 ]; do
  case $1 in
    --fuzz) fuzz=1 ;;
    --fuzz-sample) fuzz_sample=${2:?}; shift ;;
    --fuzz-jobs) fuzz_jobs=${2:?}; shift ;;
    --t262-base) t262_base=${2:?}; shift ;;
    --no-bench) bench=0 ;;
    *) usage ;;
  esac
  shift
done
if [ -n "$t262_base" ]; then
  if [ ! -f "$t262_base" ]; then
    echo "no test262 baseline $t262_base"
    exit 2
  fi
  t262_base="$(cd "$(dirname "$t262_base")" && pwd)/$(basename "$t262_base")"
fi
[ "$level" != release ] && [ -z "$fuzz_jobs" ] && fuzz_jobs=12

cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 2
if [ "$level" = release ]; then profile=release; else profile=check-fast; fi
export TSUN_CARGO_PROFILE=$profile
test262=${TSUN_TEST262:-../test262}
# TSUN_JOBS=n: as if the machine had n threads (a release run on a machine in use).
threads=${TSUN_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || nproc 2>/dev/null || echo 8)}

logs=target/check
mkdir -p "$logs"
rm -f target/check/*.log target/check/*.status target/check/t262-base.txt target/check/t262-changed.txt target/check/t262-again.txt
# A copy of the baseline: it may be this directory's t262.txt, which the run writes anew.
[ -n "$t262_base" ] && cp "$t262_base" "$logs/t262-base.txt"
started=$(date +%s)

# ---------------------------------------------------------------------------------------------
# Steps. A step runs a command with its output in $logs/<name>.log and leaves
# "<exit status> <seconds>" in $logs/<name>.status.

step() {
  local name=$1
  shift
  local t0 rc
  t0=$(date +%s)
  "$@" >"$logs/$name.log" 2>&1
  rc=$?
  echo "$rc $(($(date +%s) - t0))" >"$logs/$name.status"
  if [ $rc = 0 ]; then echo "  done    $name ($(($(date +%s) - t0)) s)"; else echo "  FAILED  $name ($(($(date +%s) - t0)) s)"; fi
  return $rc
}

# The builds of tsun-dev, by name: its features and its target directory (the scripts of tests/
# look for each in its own). The default one in accept and release builds every default member of
# the workspace (the C API's libraries too), as `cargo build --release` does.
build() {
  local name=$1 j=$2 features= dir=
  case $name in
    loop) features=loop-dispatch dir=target/loop ;;
    stats) features=stats dir=target/stats ;;
    noic) features=no-ic dir=target/noic ;;
    jit) features=dere dir=target/jit ;;
    jit-stats) features=dere,stats dir=target/jit-stats ;;
    limit) features=mem-limit dir=target/limit ;;
    fuzz) features=mem-limit,fuzz dir=target/fuzz ;;
  esac
  local args=(build -j "$j" --profile "$profile")
  [ "$name" = default ] && [ "$level" != quick ] || args+=(-p tsun-dev)
  [ -n "$features" ] && args+=(--features "$features")
  [ -n "$dir" ] && args+=(--target-dir "$dir")
  step "build-$name" cargo "${args[@]}"
}

# The unit tests: the workspace's, and tsundere-vm's with `dere`, at once, each in a target
# directory of its own (target/test, target/test-dere), so that they build while the default
# build holds target/: a test unwinds where the profiles abort, so cargo builds every dependency
# anew for them anyway.
unit_tests() {
  step cargo-test cargo test -j "$1" --profile "$profile" --no-fail-fast --target-dir target/test
}
unit_tests_dere() {
  step cargo-test-dere cargo test -j "$1" --profile "$profile" --no-fail-fast --target-dir target/test-dere -p tsundere-vm --features dere
}

test262() {
  step test262 bun tests/test262.ts "$test262" --jobs "$1" --out "$logs/t262.txt" || return 1
  [ -z "$t262_base" ] ||
    step test262-diff bun tests/test262-diff.ts "$logs/t262-base.txt" "$logs/t262.txt" --changed "$logs/t262-changed.txt"
}

# The tests whose outcome changed are run again, alone, when the other steps are done: a test that
# passes in a fraction of a second alone can reach the time limit while builds load the machine.
# Their outcomes in that run replace the first ones (in t262.txt too), and the baseline is compared
# again. More than 500 changed: a real change, not run again.
test262_again() {
  local n
  n=$(grep -c . "$logs/t262-changed.txt" 2>/dev/null) || n=0
  { [ "$n" -gt 0 ] && [ "$n" -le 500 ]; } || return 0
  mv -f "$logs/test262-diff.log" "$logs/test262-diff-first.log"
  step test262-again bun tests/test262.ts "$test262" --only "$logs/t262-changed.txt" --jobs 4 --out "$logs/t262-again.txt" || return 1
  awk -F'\t' 'NR == FNR { again[$2] = $0; next } ($2 in again) { print again[$2]; next } { print }' \
    "$logs/t262-again.txt" "$logs/t262.txt" >"$logs/t262-merged.txt" && mv -f "$logs/t262-merged.txt" "$logs/t262.txt"
  step test262-diff bun tests/test262-diff.ts "$logs/t262-base.txt" "$logs/t262.txt"
}

fuzzer() {
  local args=(tests/verify-fuzz.ts)
  [ "$level" != release ] && args+=(--sample "$fuzz_sample")
  [ -n "$fuzz_jobs" ] && args+=(--jobs "$fuzz_jobs")
  step fuzz bun "${args[@]}"
}

# ---------------------------------------------------------------------------------------------
# The levels.

echo "check $level: the $profile profile, $threads threads, the logs in $logs/"
trap 'kill $(jobs -p) 2>/dev/null; exit 130' INT TERM

if [ "$level" = quick ]; then
  build default "$threads" &
  p1=$!
  build jit "$threads" &
  p2=$!
  built=1
  wait $p1 || built=0
  wait $p2 || built=0
  [ $built = 1 ] &&
    step net bun tests/run.ts --exec tsun,verify,bytecode,tree,jit,jit-off,jit-fuel1,jit-fuel7,jit-fuel100,jit-all,jit-all-fuel7
else
  # All the builds at once, the unit tests' too, each cargo with -j of twice its share of the
  # threads (a build spends much of its time in one crate on one thread).
  n=9
  [ $fuzz = 1 ] && n=10
  j=$((2 * threads / n))
  [ $j -lt 2 ] && j=2
  pids=()
  for v in default loop stats jit jit-stats; do
    build "$v" "$j" &
    pids+=($!)
  done
  build noic "$j" &
  (build limit "$j" && test262 8) &
  unit_tests "$j" &
  unit_tests_dere "$j" &
  [ $fuzz = 1 ] && (build fuzz "$j" && fuzzer) &
  built=1
  for p in "${pids[@]}"; do wait "$p" || built=0; done
  if [ $built = 1 ]; then
    step net bun tests/run.ts &
    step capi bun tests/capi.ts &
  fi
  wait
  [ -n "$t262_base" ] && [ -f "$logs/test262-diff.status" ] && [ "$(cut -d' ' -f1 "$logs/test262-diff.status")" != 0 ] && test262_again
  # The benchmarks alone on the machine: their numbers are timings.
  [ "$level" = release ] && [ $bench = 1 ] && step bench bun bench/run.ts
fi

# ---------------------------------------------------------------------------------------------
# The summary: a line per step, with the counts its log holds.

sum_build() {
  local n
  n=$(grep -c '^ *Compiling ' "$1")
  if [ "$n" = 0 ]; then echo "fresh"; else echo "$n crates compiled"; fi
}
sum_net() {
  awk '/^executor +pass +fail +skip/ { t = 1; next }
       t && NF == 4 { p += $2; f += $3; s += $4; next }
       t && NF == 0 { t = 0 }
       / cases, [0-9]+ executors/ { c = $1; e = $3 }
       END { printf "%s cases on %s executors: %d pass, %d fail, %d skip", c, e, p, f, s }' "$1"
}
sum_cargo_test() {
  awk '/^test result:/ { n++; for (i = 1; i < NF; i++) { if ($(i+1) ~ /^passed/) p += $i; if ($(i+1) ~ /^failed/) f += $i; if ($(i+1) ~ /^ignored/) g += $i } }
       END { printf "%d passed, %d failed, %d ignored (%d test binaries)", p, f, g, n }' "$1"
}
sum_t262() {
  awk '$1 == "total" { printf "%s pass, %s fail, %s unsupported, %s timeout, %s memory, %s skipped (%s)", $2, $3, $4, $5, $6, $7, $8 }' "$1"
}
sum_t262_diff() { grep '^tests ' "$1"; }
sum_t262_again() { echo "$(grep -c . "$logs/t262-changed.txt") tests whose outcome changed, run again alone"; }
sum_fuzz() {
  awk '/^scanned/ { sub(/ \(.*/, ""); s = $0 }
       /^ran [0-9]+ accepted/ { r = $2 }
       /CRASHES/ { c = $1 }
       END { printf "%s; ran %s: %d crashes", s, r, c }' "$1"
}
sum_bench() {
  awk 'NR == 1 { e = NF; next } !done && NF == 0 { done = 1 } !done { p++ }
       /CHECKSUM MISMATCH/ { m++ } /^[a-z0-9]+ \/ [a-z0-9-]+: / { x++ }
       END { printf "%d programs on %d engines, %d errors, %d checksum mismatches (the table: the log)", p, e, x, m }' "$1"
}
sum_last() { grep -v '^[[:space:]]*$' "$1" | tail -1 | cut -c1-100; }

failed=0
line() {
  local name=$1 what=$2 rc secs
  if [ ! -f "$logs/$name.status" ]; then
    printf "  %-7s %-16s %6s  %s\n" "--" "$name" "" "not run"
    failed=1
    return
  fi
  read -r rc secs <"$logs/$name.status"
  if [ "$rc" = 0 ]; then
    printf "  %-7s %-16s %4s s  %s\n" ok "$name" "$secs" "$($what "$logs/$name.log")"
  else
    printf "  %-7s %-16s %4s s  %s\n" FAILED "$name" "$secs" "$($what "$logs/$name.log")"
    failed=1
  fi
}

echo
echo "check $level ($profile), $(($(date +%s) - started)) s:"
if [ "$level" = quick ]; then
  builds="default jit"
else
  builds="default loop stats noic jit jit-stats limit"
  [ $fuzz = 1 ] && builds="$builds fuzz"
fi
for b in $builds; do line "build-$b" sum_build; done
line net sum_net
if [ "$level" != quick ]; then
  line cargo-test sum_cargo_test
  line cargo-test-dere sum_cargo_test
  line capi sum_last
  line test262 sum_t262
  [ -f "$logs/test262-again.status" ] && line test262-again sum_t262_again
  [ -n "$t262_base" ] && line test262-diff sum_t262_diff
  [ $fuzz = 1 ] && line fuzz sum_fuzz
  [ "$level" = release ] && [ $bench = 1 ] && line bench sum_bench
fi
# The net skips an executor whose binary is missing; here that is a failure.
want=17
[ "$level" = quick ] && want=11
if [ -f "$logs/net.log" ] && ! grep -q " cases, $want executors" "$logs/net.log"; then
  echo "  FAILED  the net ran on fewer than $want executors ($logs/net.log)"
  failed=1
fi
if [ $failed = 0 ]; then echo "ok"; else echo "FAILED: the logs are in $logs/"; fi
exit $failed
