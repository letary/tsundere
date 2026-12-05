#!/usr/bin/env bash
# Builds bench/engines/hostcalls.node, the node addon of the host-call benchmark (bench/napi), with
# clang-cl against the headers and node.lib node-gyp keeps for the installed node
# (%LOCALAPPDATA%/node-gyp/Cache/<version>: `npx node-gyp install` fetches them once).
# Usage: bash bench/build-napi.sh
# Flags use the dash form and outputs are relative: Git Bash rewrites `/O2` and `-FoC:/..` into paths.
set -e
HERE="$(cygpath -m "$(cd "$(dirname "$0")" && pwd)")"
VERSION="$(node -p process.versions.node)"
GYP="$(cygpath -m "$LOCALAPPDATA/node-gyp/Cache/$VERSION")"
LLVM="/c/Program Files (x86)/Microsoft Visual Studio/2019/BuildTools/VC/Tools/Llvm/x64"
mkdir -p "$HERE/engines"
cd "$HERE/engines"
"$LLVM/bin/clang-cl.exe" -nologo -O2 -MD -LD -I "$GYP/include/node" "$HERE/napi/hostcalls.c" "$GYP/x64/node.lib" -Fehostcalls.node
rm -f hostcalls.exp hostcalls.lib hostcalls.obj
