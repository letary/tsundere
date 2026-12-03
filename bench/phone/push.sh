#!/usr/bin/env bash
# Builds the engines for arm64 Android and pushes them with the benchmarks to a phone attached
# over adb. Nothing is installed: the binaries run from /data/local/tmp/tsun-dev.
#
#   bash bench/phone/push.sh [path to lecodes-next]
#   adb shell sh /data/local/tmp/tsun-dev/run.sh
#
# The QuickJS baseline is built from the LeCodes checkout's sources with the NDK's clang (-O3).
# Build from a tree nobody is editing (a `git worktree` of a commit is the easy way).
set -e
LECODES="$(cygpath -m "${1:-/c/Users/Den/Desktop/LeCodes/lecodes-next}")"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
SDK="${ANDROID_HOME:-$LOCALAPPDATA/Android/Sdk}"
NDK="$(cygpath -m "$(ls -d "$SDK"/ndk/*/ | sort -V | tail -1)toolchains/llvm/prebuilt/windows-x86_64/bin")"
ADB="$SDK/platform-tools/adb.exe"
T=aarch64-linux-android
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK/${T}24-clang.cmd"
export CC_aarch64_linux_android="$NDK/${T}24-clang.cmd" AR_aarch64_linux_android="$NDK/llvm-ar.exe"

cd "$ROOT"
cargo build --release -p tsun-dev --target $T
cargo build --release -p tsun-dev --target $T --features loop-dispatch --target-dir target/loop
cargo build --release -p tsun-dev --target $T --features dere --target-dir target/jit

STAGE="$(mktemp -d)"
cp target/$T/release/tsun-dev "$STAGE/tsun-dev"
cp target/loop/$T/release/tsun-dev "$STAGE/tsun-dev-loop"
cp target/jit/$T/release/tsun-dev "$STAGE/tsun-dev-jit"
Q="$LECODES/runtime/native/quickjs"
"$NDK/${T}24-clang.cmd" -O3 -DNDEBUG -D_GNU_SOURCE '-DCONFIG_VERSION="lecodes"' -DCONFIG_BIGNUM -fno-strict-aliasing \
  -I "$Q" bench/qjs_host.c "$Q/quickjs.c" "$Q/libregexp.c" "$Q/libunicode.c" "$Q/dtoa.c" "$Q/cutils.c" -lm \
  -o "$STAGE/qjs"
for f in bench/*.js; do
  b="$(basename "$f" .js)"
  [ "$b" = driver ] || cat "$f" bench/driver.js > "$STAGE/$b.js"
done
for f in bench/typed/*.ts; do
  cat "$f" bench/driver.js > "$STAGE/$(basename "$f" .ts).typed.ts"
done
cp bench/phone/run.sh "$STAGE/run.sh"

export MSYS_NO_PATHCONV=1
"$ADB" shell 'rm -rf /data/local/tmp/tsun-dev; mkdir -p /data/local/tmp/tsun-dev'
"$ADB" push "$(cygpath -w "$STAGE")\\." /data/local/tmp/tsun-dev/
"$ADB" shell 'cd /data/local/tmp/tsun-dev && chmod 755 tsun-dev tsun-dev-loop tsun-dev-jit qjs run.sh'
echo "pushed; run: adb shell sh /data/local/tmp/tsun-dev/run.sh"
