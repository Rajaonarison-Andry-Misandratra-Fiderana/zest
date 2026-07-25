#!/bin/sh
# Build rind (release) and install to ~/.local/bin (override with PREFIX).
set -eu
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"
BINDIR="$PREFIX/bin"
echo "rind: building (release)…"
cargo build --release
mkdir -p "$BINDIR"
install -m 0755 target/release/rind "$BINDIR/rind"
echo "rind: installed → $BINDIR/rind"
case ":$PATH:" in
  *":$BINDIR:"*) : ;;
  *) echo "rind: note — $BINDIR not on PATH; add: export PATH=\"$BINDIR:\$PATH\"" ;;
esac
"$BINDIR/rind" --help >/dev/null && echo "rind: ok. Try:  rind why dbus"
