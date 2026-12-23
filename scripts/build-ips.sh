#!/usr/bin/env bash
# Compiles the face programs in assets/ips and the skin programs in assets/ips/skin
# into crates/human_core/programs, and the clothing programs in assets/ips/clothes
# into crates/human_clothes/programs. Compile all hair programs and imported
# libraries as one source set for bevy_human_hair.
#
#   scripts/build-ips.sh [IPC] [--hair-only]
#
# IPC is the Infinite Props compiler `ipc` of SDK 2.1.2 (by default `ipc` on PATH, or
# $IPROP_SDK/bin/ipc). Each face .iprop gets a .sha256 file with the hash of its source.
# The skin programs share source files, so they get one hash of all their sources.
# A test of human_core fails when a source changed and this script did not run.
set -euo pipefail
export LC_ALL=C

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IPC="${1:-${IPROP_SDK:+$IPROP_SDK/bin/ipc}}"
IPC="${IPC:-ipc}"
SOURCES="$ROOT/assets/ips"
DEST="$ROOT/crates/human_core/programs"

HAIR_DEST="$ROOT/crates/bevy_human_hair/programs"
mkdir -p "$HAIR_DEST"
(
    cd "$SOURCES/hair"
    for source in *.ips; do
        grep -q '^asset ' "$source" || continue
        "$IPC" "$source" -o "$HAIR_DEST/${source%.ips}.iprop" >/dev/null
        echo "compiled hair/$source"
    done
    # Include file boundaries and library names. LC_ALL=C fixes the order.
    for source in *.ips; do
        printf '%s\0' "$source"
        cat "$source"
        printf '\0'
    done | shasum -a 256 | cut -d ' ' -f 1 >"$HAIR_DEST/sources.sha256"
    (cd "$HAIR_DEST" && shasum -a 256 *.iprop >programs.sha256)
)
if [[ "${2:-}" == "--hair-only" ]]; then exit 0; fi

mkdir -p "$DEST"
for name in pupil lashes eyebrows teeth tongue; do
    "$IPC" "$SOURCES/$name.ips" -o "$DEST/$name.iprop" >/dev/null
    shasum -a 256 "$SOURCES/$name.ips" | cut -d ' ' -f 1 >"$DEST/$name.sha256"
    echo "compiled $name.ips"
done

mkdir -p "$DEST/skin"
for source in "$SOURCES"/skin/*.ips; do
    name="$(basename "$source" .ips)"
    # A file without an asset is a material library. The programs that import it contain it.
    grep -q '^asset ' "$source" || continue
    "$IPC" "$source" -o "$DEST/skin/$name.iprop" >/dev/null
    echo "compiled skin/$name.ips"
done
# The scalp shares the hairline and the part with the hair programs.
cat "$SOURCES"/skin/*.ips "$SOURCES/hair/layout.ips" | shasum -a 256 | cut -d ' ' -f 1 >"$DEST/skin/sources.sha256"

CLOTHES_DEST="$ROOT/crates/human_clothes/programs"
mkdir -p "$CLOTHES_DEST"
# The fabrics, the trims and the patterns of the garments. They get one hash of all sources.
for part in fabrics trims patterns; do
    mkdir -p "$CLOTHES_DEST/$part"
    for source in "$SOURCES/clothes/$part"/*.ips; do
        name="$(basename "$source" .ips)"
        grep -q '^asset ' "$source" || continue
        "$IPC" "$source" -o "$CLOTHES_DEST/$part/$name.iprop" >/dev/null
        echo "compiled clothes/$part/$name.ips"
    done
done
cat "$SOURCES"/clothes/{fabrics,trims,patterns}/*.ips | shasum -a 256 | cut -d ' ' -f 1 >"$CLOTHES_DEST/sources.sha256"
for name in trousers shoes tunic belt; do
    "$IPC" "$SOURCES/clothes/$name.ips" -o "$CLOTHES_DEST/$name.iprop" >/dev/null
    shasum -a 256 "$SOURCES/clothes/$name.ips" | cut -d ' ' -f 1 >"$CLOTHES_DEST/$name.sha256"
    echo "compiled clothes/$name.ips"
done

# The light and the courtyard of `human_stage`.
STAGE_DEST="$ROOT/crates/human_preview/programs"
mkdir -p "$STAGE_DEST"
for source in "$SOURCES"/stage/*.ips; do
    name="$(basename "$source" .ips)"
    "$IPC" "$source" -o "$STAGE_DEST/$name.iprop" >/dev/null
    echo "compiled stage/$name.ips"
done
cat "$SOURCES"/stage/*.ips | shasum -a 256 | cut -d ' ' -f 1 >"$STAGE_DEST/sources.sha256"
