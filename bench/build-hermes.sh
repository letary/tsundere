#!/usr/bin/env bash
# Builds bench/engines/hermes.exe: Hermes from source, the tag React Native ships (its
# packages/react-native/sdks/.hermesv1version; v0.89.0's by default), a release build with clang-cl.
# clang, as Hermes is built for Android and iOS: MSVC has no computed goto, and Hermes's
# interpreter would fall back to a switch. The JIT stays off (HERMESVM_ALLOW_JIT=0, the default,
# as React Native ships it).
# Usage: bash bench/build-hermes.sh [tag] [source dir]   (the source is cloned there if missing)
set -e
TAG="${1:-hermes-v260318099.0.9}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(dirname "$HERE")"
SRC="${2:-$ROOT/target/hermes/src}"
BUILD="$ROOT/target/hermes/build"
VS="/c/Program Files (x86)/Microsoft Visual Studio/2019/BuildTools"
LLVM="$(cygpath -m "$VS/VC/Tools/Llvm/x64/bin")"
[ -d "$SRC" ] || git clone --depth 1 --branch "$TAG" https://github.com/facebook/hermes.git "$SRC"
mkdir -p "$BUILD" "$HERE/engines"
# Hermes sets a target's exceptions and RTTI with GCC's flags under clang-cl, which ignores them:
# give clang-cl the MSVC ones, as an MSVC build gets (/EHs-c- for the VM). The default for the
# rest is -EHsc, below: JSI throws, and asks for /EHsc only of MSVC proper.
sed -i '/^function(hermes_update_cxx_flags/,/^endfunction/s/if (GCC_COMPATIBLE)/if (GCC_COMPATIBLE AND NOT CLANG_CL)/' \
  "$SRC/cmake/modules/Hermes.cmake"
# The compiler's environment (INCLUDE, LIB, LIBPATH), from vcvars64.bat through a batch file: cmd
# will not take a quoted path with spaces from Git Bash.
printf '@call "%s" >nul 2>nul\r\n@set\r\n' "$(cygpath -w "$VS/VC/Auxiliary/Build/vcvars64.bat")" > "$BUILD/env.bat"
while IFS='=' read -r k v; do
  case "$k" in INCLUDE|LIB|LIBPATH) export "$k=$v" ;; esac
done < <(cmd //c "$(cygpath -w "$BUILD/env.bat")" 2>/dev/null | tr -d '\r')
# Hermes adds -Werror=undef, and clang-cl does not define __GNUC__ (which reads as 0: the MSVC
# path, as meant); the release flags come after it on the command line. Dash forms: Git Bash
# rewrites `/O2` into a path.
cmake -S "$SRC" -B "$BUILD" -G Ninja -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_C_COMPILER="$LLVM/clang-cl.exe" -DCMAKE_CXX_COMPILER="$LLVM/clang-cl.exe" \
  -DCMAKE_LINKER="$LLVM/lld-link.exe" -DHERMES_ENABLE_TEST_SUITE=OFF \
  -DCMAKE_C_FLAGS_RELEASE="-O2 -Ob2 -DNDEBUG -Wno-undef" \
  -DCMAKE_CXX_FLAGS_RELEASE="-O2 -Ob2 -DNDEBUG -Wno-undef -EHsc"
cmake --build "$BUILD" --target hermes
cp "$BUILD/bin/hermes.exe" "$HERE/engines/hermes.exe"
git -C "$SRC" describe --tags > "$HERE/engines/hermes.version" 2>/dev/null || echo "$TAG" > "$HERE/engines/hermes.version"
