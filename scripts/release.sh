#!/usr/bin/env bash
# Publishes a release of tsundere to crates.io: `bash scripts/release.sh [version] [options]`.
#
#   bash scripts/release.sh             releases the version Cargo.toml has
#   bash scripts/release.sh 0.2.0       sets the version first (Cargo.toml, Cargo.lock; one commit)
#   bash scripts/release.sh --dry-run   checks everything and says what it would do
#   bash scripts/release.sh --full      runs the whole acceptance (tests/check.sh accept: every
#                                       build, the unit tests, test262) instead of the quick check
#   bash scripts/release.sh --no-check  runs no check of the code at all
#   bash scripts/release.sh --jobs N    compiles on N threads (half the machine's when not given,
#                                       so that the machine stays usable; a build is that slower)
#
# It makes sure of what a release by hand gets wrong: the tree is clean, the branch is main, the
# commit is the one GitHub's main has (it pushes main when it is behind), the tag is new, the
# quick check passes (tests/check.sh quick, a minute or two: the two builds and every case of the
# net on them; the acceptance is run while the work is done, and here with --full), and every
# crate builds from the archive crates.io will get. Then the
# crates are published one by one, each after the ones it depends on (`CRATES`), the tag is put
# on that very commit and pushed, and a GitHub release is made when `gh` is installed.
#
# A version is published once: crates.io keeps it for good (it can be yanked, never replaced).
# A run that stopped half way is run again: the crates already there are left alone.
#
# The token is cargo's: `cargo login` once, or CARGO_REGISTRY_TOKEN.
set -euo pipefail
cd "$(dirname "$0")/.."

# The published crates, each after its dependencies. (tsundere-capi and tsun-dev are not
# published: `publish = false`.)
CRATES="tsundere-regexp tsundere-core tsundere-compiler tsundere-builtins tsundere-jit tsundere-vm"

version=""; dry=0; check=quick; jobs=""; want_jobs=0
for a in "$@"; do
  if [ "$want_jobs" = 1 ]; then jobs="$a"; want_jobs=0; continue; fi
  case "$a" in
    --dry-run) dry=1 ;;
    --jobs) want_jobs=1 ;;
    --full) check=accept ;;
    --no-check) check="" ;;
    -*) echo "unknown option $a" >&2; exit 2 ;;
    *) version="${a#v}" ;;
  esac
done
cores=$(getconf _NPROCESSORS_ONLN 2>/dev/null || nproc 2>/dev/null || echo 8)
[ -n "$jobs" ] || jobs=$((cores / 2))
{ [[ "$jobs" =~ ^[0-9]+$ ]] && [ "$jobs" -ge 1 ]; } || { echo "--jobs takes a number of threads" >&2; exit 2; }
# The check runs two builds at once, each on its threads.
export TSUN_JOBS=$(((jobs + 1) / 2))
say() { printf '%s\n' "$*"; }
die() { printf 'release: %s\n' "$*" >&2; exit 1; }
run() { if [ "$dry" = 1 ]; then say "  would run: $*"; else "$@"; fi; }

[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || die "not on main"
[ -z "$(git status --porcelain)" ] || die "the working tree has changes: commit or drop them first"

# The workspace's one version: `[workspace.package]`'s, and beside each crate's path in
# `[workspace.dependencies]`.
current=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -n "$current" ] || die "no version under [workspace.package] in Cargo.toml"
if [ -n "$version" ] && [ "$version" != "$current" ]; then
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+].+)?$ ]] || die "\"$version\" is not a version (1.2.3)"
  say "version $current -> $version"
  if [ "$dry" = 0 ]; then
    sed -i "/^\[workspace\.package\]/,/^\[/s/^version = \"$current\"/version = \"$version\"/" Cargo.toml
    sed -i "/path = \"crates\//s/version = \"$current\"/version = \"$version\"/" Cargo.toml
    # The lock file's entries of the workspace's own crates follow the manifest.
    cargo metadata --offline --format-version 1 >/dev/null || die "Cargo.lock does not fit Cargo.toml after the change"
    left=$(grep -c "path = \"crates/.*version = \"$current\"" Cargo.toml || true)
    [ "$left" = 0 ] || die "a crate of the workspace still names $current in Cargo.toml"
    git commit -q -am "release: v$version"
  else
    say "  would set the version in Cargo.toml and Cargo.lock and commit \"release: v$version\""
  fi
else
  version="$current"
fi
tag="v$version"

git remote get-url origin >/dev/null 2>&1 || die "no remote named origin"
head=$(git rev-parse HEAD)
remote=$(git ls-remote origin refs/heads/main | cut -f1)
if [ "$remote" != "$head" ]; then
  if [ -n "$remote" ] && ! git merge-base --is-ancestor "$remote" "$head" 2>/dev/null; then
    die "GitHub's main ($remote) is not behind this commit: fetch and sort it out first"
  fi
  say "GitHub's main is behind: pushing main"
  run git push origin main
  [ "$dry" = 1 ] || [ "$(git ls-remote origin refs/heads/main | cut -f1)" = "$head" ] || die "the push did not land"
fi
[ -z "$(git ls-remote origin "refs/tags/$tag")" ] || die "the tag $tag is already on GitHub: a released version is not released again, take the next one"

# What crates.io has of a crate: its newest version, or nothing.
published() { cargo search --limit 1 "$1" 2>/dev/null | sed -n "s/^$1 = \"\([^\"]*\)\".*/\1/p"; }

say "releasing $tag at $(git rev-parse --short HEAD): $(git log -1 --format=%s)"

if [ -n "$check" ]; then
  say "the check (tests/check.sh $check):"
  bash tests/check.sh "$check" || die "the check failed: target/check/ has each step's log"
else
  say "no check of the code is run (--no-check)"
fi

# Each crate as crates.io will get it, built from its archive against the others' archives.
# Cargo takes a registry's crate of a version it has unpacked or compiled before as unchanged, so
# what an earlier packaging of this version left would stand in for this one's archives (a crate
# then fails against a tsundere-core of some days ago, or passes against it). So the archives are
# built in a directory of their own, emptied first, and the copies cargo unpacked of them are
# dropped.
say "packaging (each crate is built from its archive):"
rm -rf target/release-package
for crate in $CRATES; do
  for stale in "${CARGO_HOME:-$HOME/.cargo}"/registry/src/-*/"$crate-$version"; do
    [ -d "$stale" ] && rm -rf "$stale"
  done
done
CARGO_TARGET_DIR=target/release-package cargo package --workspace -j "$jobs" >target/release-package.log 2>&1 || die "a crate does not build from its archive: target/release-package.log"

for crate in $CRATES; do
  if [ "$(published "$crate")" = "$version" ]; then
    say "$crate $version is on crates.io already"
  else
    say "publishing $crate $version"
    run cargo publish -j "$jobs" -p "$crate"
  fi
done

run git tag "$tag" "$head"
run git push origin "$tag"
if command -v gh >/dev/null; then
  run gh release create "$tag" --verify-tag --title "$tag" --generate-notes
else
  say "gh (the GitHub CLI) is not installed: the tag is pushed, no GitHub release was made"
fi
[ "$dry" = 1 ] && { say "dry run: nothing was published or pushed"; exit 0; }
say "published: https://crates.io/crates/tsundere-vm/$version"
