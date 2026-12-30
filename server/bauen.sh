#!/bin/sh
# Baut eve-handelstool-server.tar.gz. Läuft unter Linux mit Rust, dem Ziel x86_64-unknown-linux-musl und musl-gcc
# (Debian/Ubuntu: Paket musl-tools).
set -eu
cd "$(dirname "$0")/.."
ziel=x86_64-unknown-linux-musl
CC_x86_64_unknown_linux_musl=musl-gcc cargo build --release --locked --target $ziel --target-dir "${CARGO_TARGET_DIR:-target}"
prog="${CARGO_TARGET_DIR:-target}/$ziel/release/eve-handelstool"
if ldd "$prog" 2>&1 | grep -q '=>'; then echo "Das Programm ist nicht statisch gebaut." >&2; exit 1; fi
sh server/packen.sh "$prog"
