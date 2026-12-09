#!/usr/bin/env bash
# Compiles the face programs in assets/ips into crates/human_core/programs.
#
#   scripts/build-ips.sh [IPC]
#
# IPC is the Infinite Props compiler `ipc` of SDK 1.1.0 (by default `ipc` on PATH, or
# $IPROP_SDK/bin/ipc). Each .iprop gets a .sha256 file with the hash of its source.
# A test of human_core fails when a source changed and this script did not run.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IPC="${1:-${IPROP_SDK:+$IPROP_SDK/bin/ipc}}"
IPC="${IPC:-ipc}"
SOURCES="$ROOT/assets/ips"
DEST="$ROOT/crates/human_core/programs"

mkdir -p "$DEST"
for name in pupil lashes eyebrows; do
    "$IPC" "$SOURCES/$name.ips" -o "$DEST/$name.iprop" >/dev/null
    shasum -a 256 "$SOURCES/$name.ips" | cut -d ' ' -f 1 >"$DEST/$name.sha256"
    echo "compiled $name.ips"
done
