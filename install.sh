#!/bin/sh
# Build the whole zest workspace (release) and install the unified `zest` binary
# (plus the three standalone tools for back-compat).
set -eu
cd "$(dirname "$0")"

# Preflight: fail early with a fix, not a cryptic "command not found".
command -v cargo >/dev/null 2>&1 || {
    echo "zest: needs a Rust toolchain (cargo) — not found." >&2
    echo "      install:  https://rustup.rs" >&2
    echo "      or:       curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
    exit 1
}
command -v cc >/dev/null 2>&1 || command -v gcc >/dev/null 2>&1 || {
    echo "zest: needs a C compiler (cc/gcc) to build the tree-sitter grammars — not found." >&2
    echo "      Debian/Ubuntu: sudo apt install build-essential" >&2
    echo "      Fedora: sudo dnf install gcc   ·   Arch: sudo pacman -S gcc" >&2
    exit 1
}

PREFIX="${PREFIX:-$HOME/.local}"; BINDIR="$PREFIX/bin"
echo "zest: building zest + pith + rind + magnus + peel + grove (release)…"
cargo build --release --workspace
mkdir -p "$BINDIR"
for b in zest pith rind magnus peel grove; do install -m 0755 "target/release/$b" "$BINDIR/$b"; done
echo "zest: installed → $BINDIR/{zest,pith,rind,magnus,peel,grove}"
case ":$PATH:" in *":$BINDIR:"*) : ;; *) echo "zest: note — $BINDIR not on PATH";; esac

# Man page → `man zest`.
MANDIR="$PREFIX/share/man/man1"
if [ -f docs/zest.1 ]; then
    mkdir -p "$MANDIR" && install -m 0644 docs/zest.1 "$MANDIR/zest.1" && echo "zest: man page → $MANDIR/zest.1 (try: man zest)"
fi

# Shell completions, generated from the binary itself (single source of truth).
ZEST="$BINDIR/zest"
bash_dir="$PREFIX/share/bash-completion/completions"
zsh_dir="$PREFIX/share/zsh/site-functions"
fish_dir="${XDG_CONFIG_HOME:-$HOME/.config}/fish/completions"
mkdir -p "$bash_dir" "$zsh_dir" "$fish_dir" 2>/dev/null || true
"$ZEST" completions bash > "$bash_dir/zest"       2>/dev/null && echo "zest: bash completion → $bash_dir/zest"
"$ZEST" completions zsh  > "$zsh_dir/_zest"        2>/dev/null && echo "zest: zsh  completion → $zsh_dir/_zest"
"$ZEST" completions fish > "$fish_dir/zest.fish"   2>/dev/null && echo "zest: fish completion → $fish_dir/zest.fish"

"$BINDIR/zest" --help >/dev/null && echo "zest: ok. Try:  zest <symbol>   ·   zest install   ·   man zest"
