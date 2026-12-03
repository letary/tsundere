#!/system/bin/sh
# Runs on the phone (see push.sh). Minimum of 5 runs, pinned to the last core (the prime one on
# an 8-core SoC). Output goes through a file, not a pipe into `head`: closing a pipe early would
# kill the program on its next print.
cd /data/local/tmp/tsun-dev
run() { taskset 80 "$@" > out.txt 2>&1; }
best() { for i in 1 2 3 4 5; do run "$@"; tail -1 out.txt; done | sort -n | head -1; }
sum() { run "$@"; head -1 out.txt; }
for f in *.js; do
  b="${f%.js}"
  echo "$b sums: tsun=$(sum ./tsun-dev run $f) loop=$(sum ./tsun-dev-loop run $f) qjs=$(sum ./qjs $f)"
  echo "$b ms: tsun=$(best ./tsun-dev run $f) loop=$(best ./tsun-dev-loop run $f) qjs=$(best ./qjs $f)"
done
for f in *.typed.ts; do
  b="${f%.typed.ts}"
  echo "$b typed sums: interp=$(sum ./tsun-dev run $f) jit=$(sum ./tsun-dev-jit run $f)"
  echo "$b typed ms: interp=$(best ./tsun-dev run $f) jit=$(best ./tsun-dev-jit run $f)"
done
