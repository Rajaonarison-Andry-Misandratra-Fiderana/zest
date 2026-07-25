#!/bin/sh
# Build pith in release mode and install it to ~/.local/bin (override with PREFIX).
# No sudo, no system files. Idempotent.
set -eu

cd "$(dirname "$0")"

PREFIX="${PREFIX:-$HOME/.local}"
BINDIR="$PREFIX/bin"

echo "pith: building (release)…"
cargo build --release

mkdir -p "$BINDIR"
install -m 0755 target/release/pith "$BINDIR/pith"

echo "pith: installed → $BINDIR/pith"
case ":$PATH:" in
  *":$BINDIR:"*) : ;;
  *) echo "pith: note — $BINDIR is not on PATH. Add it:"
     echo "        export PATH=\"$BINDIR:\$PATH\"" ;;
esac

"$BINDIR/pith" --help >/dev/null && echo "pith: ok. Try:  pith --help"
