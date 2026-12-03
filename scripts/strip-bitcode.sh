#!/usr/bin/env bash
# strip-bitcode.sh — remove embedded LLVM bitcode from a Rust staticlib.
#
#   scripts/strip-bitcode.sh archive.a [archive.a ...]
#
# Pass EVERY copy Go can see, not just the one named by `#cgo LDFLAGS`: Go
# walks each local `-L` directory recursively and validates every .a/.o/.dylib/
# .so it finds, so cargo's own copies under pkg/rustpushgo/target/ (the
# build also leaves `target/release/librustpushgo.a` and
# `target/release/deps/librustpushgo-<hash>.a`) trip the check as well.
# The Makefile and Dockerfile pass `find ... -name 'librustpushgo*.a'`.
#
# Why: rustc's precompiled standard library (core, alloc, std, compiler_builtins,
# ...) is built with embedded bitcode, so every Rust `staticlib` contains object
# members with a passive bitcode section (.llvmbc/.llvmcmd on ELF,
# __LLVM,__bitcode/__LLVM,__cmdline on Mach-O). Go 1.27.4 and 1.26.11 reject
# such archives when they are named in `#cgo LDFLAGS`:
#     disallowed LTO section __LLVM,__bitcode in #cgo LDFLAGS: .../librustpushgo.a
# (golang/go#83126). The sections are inert for a normal, non-LTO link, so
# dropping them is safe.
#
# TEMPORARY: delete this script (and its callers in the Makefile and Dockerfile)
# once the minimum Go release for this repo includes the upstream fix.
#
# Idempotent. Never fails the build for a missing macOS tool; it warns instead,
# because older Go releases do not need the strip.

set -euo pipefail

[ $# -ge 1 ] || { echo "usage: $0 <staticlib.a> [...]" >&2; exit 2; }
for f in "$@"; do
  [ -f "$f" ] || { echo "error: strip-bitcode: not a file: $f" >&2; exit 2; }
done

case "$(uname -s)" in
  Darwin)
    objcopy=""
    if command -v llvm-objcopy >/dev/null 2>&1; then
      objcopy="$(command -v llvm-objcopy)"
    elif command -v rustc >/dev/null 2>&1; then
      sysroot="$(rustc --print sysroot)"
      host="$(rustc -vV | sed -n 's/^host: //p')"
      [ -x "$sysroot/lib/rustlib/$host/bin/llvm-objcopy" ] && objcopy="$sysroot/lib/rustlib/$host/bin/llvm-objcopy"
    fi
    if [ -z "$objcopy" ] && command -v brew >/dev/null 2>&1; then
      p="$(brew --prefix llvm 2>/dev/null || true)/bin/llvm-objcopy"
      [ -x "$p" ] && objcopy="$p"
    fi
    if [ -z "$objcopy" ]; then
      cat >&2 <<'EOF'
warning: strip-bitcode: no llvm-objcopy found, leaving embedded bitcode in place.
  Go 1.27.4 / 1.26.11 will then fail with "disallowed LTO section __LLVM,__bitcode".
  Fix with either:
    rustup component add llvm-tools          (then re-run make build)
    GOTOOLCHAIN=go1.26.10 make build         (a Go release without the check)
EOF
      exit 0
    fi
    for f in "$@"; do
      "$objcopy" --remove-section=__LLVM,__bitcode --remove-section=__LLVM,__cmdline "$f"
    done
    ;;
  *)
    command -v objcopy >/dev/null 2>&1 || { echo "error: strip-bitcode: objcopy not found (install binutils)" >&2; exit 1; }
    for f in "$@"; do
      objcopy --remove-section=.llvmbc --remove-section=.llvmcmd "$f"
    done
    ;;
esac
echo "strip-bitcode: $# archive(s) done"
