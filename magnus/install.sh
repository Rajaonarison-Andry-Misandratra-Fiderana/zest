#!/bin/sh
set -eu
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"; BINDIR="$PREFIX/bin"
echo "magnus: building…"; cargo build --release
mkdir -p "$BINDIR"; install -m 0755 target/release/magnus "$BINDIR/magnus"
echo "magnus: installed → $BINDIR/magnus"
command -v pith >/dev/null || echo "magnus: WARN pith not on PATH"
command -v rind >/dev/null || echo "magnus: WARN rind not on PATH"
"$BINDIR/magnus" --help >/dev/null && echo "magnus: ok. Try:  magnus <symbol>"
