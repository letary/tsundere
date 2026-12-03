#!/usr/bin/env bash
# Builds bench/engines/qjs.exe from the LeCodes checkout's prebuilt quickjs.lib (clang-cl, /MD).
# Usage: bash bench/build-qjs.sh [path to lecodes-next]
# Flags use the dash form and outputs are relative: Git Bash rewrites `/O2` and `-FoC:/..` into paths.
set -e
LECODES="$(cygpath -m "${1:-/c/Users/Den/Desktop/LeCodes/lecodes-next}")"
HERE="$(cygpath -m "$(cd "$(dirname "$0")" && pwd)")"
LLVM="/c/Program Files (x86)/Microsoft Visual Studio/2019/BuildTools/VC/Tools/Llvm/x64"
# quickjs.c divides 128-bit integers: clang's __udivti3 lives in compiler-rt, which clang-cl does not link.
RT="$(cygpath -m "$LLVM/lib/clang/12.0.0/lib/windows/clang_rt.builtins-x86_64.lib")"
mkdir -p "$HERE/engines"
cd "$HERE/engines"
"$LLVM/bin/clang-cl.exe" -nologo -O2 -MD -D_CRT_SECURE_NO_WARNINGS -I "$LECODES/runtime/native/quickjs" \
  "$HERE/qjs_host.c" "$LECODES/hosts/desktop/build-quickjs/quickjs.lib" "$RT" -Feqjs.exe
