#!/bin/sh
# Build the whole zest workspace (release) and install the three binaries.
set -eu
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"; BINDIR="$PREFIX/bin"
echo "zest: building pith + rind + magnus (release)…"
cargo build --release --workspace
mkdir -p "$BINDIR"
for b in pith rind magnus; do install -m 0755 "target/release/$b" "$BINDIR/$b"; done
echo "zest: installed → $BINDIR/{pith,rind,magnus}"
case ":$PATH:" in *":$BINDIR:"*) : ;; *) echo "zest: note — $BINDIR not on PATH";; esac
"$BINDIR/magnus" --help >/dev/null && echo "zest: ok. Try:  magnus <symbol>"
