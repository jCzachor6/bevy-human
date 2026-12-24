#!/usr/bin/env bash
# Compiles the face programs in assets/ips, the skin programs in assets/ips/skin and the
# makeup in assets/ips/makeup into crates/human_core/programs, and the clothing programs in assets/ips/clothes
# into crates/human_clothes/programs. Compile all hair programs and imported
# libraries as one source set for bevy_human_hair.
#
#   scripts/build-ips.sh [IPC] [--hair-only]
#
# IPC is the Infinite Props compiler `ipc` of SDK 2.1.2 (by default `ipc` on PATH, or
# $IPROP_SDK/bin/ipc). Its runner `ipgen` is in the same place. Each face .iprop gets a .sha256 file with the hash of its source.
# The skin programs share source files, so they get one hash of all their sources, and so does
# the makeup.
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

# The hairs of the brows and the lashes, and the crowns of the teeth. These programs list them, and the
# geometry reads the lists of the first four seeds without a runtime. One line is one hair: its row in
# `roots`, then its row in `shapes`. Any other list has its own rows. A line with the name of a
# list and the seed starts each list.
IPGEN="$(dirname "$(command -v "$IPC")")/ipgen"
IMAGE="$(mktemp)"
trap 'rm -f "$IMAGE"' EXIT
for table in lashes.hairs eyebrows.hairs teeth.shapes; do
    name="${table%.*}"
    for seed in 0 1 2 3; do
        "$IPGEN" "$DEST/$name.iprop" --seed "$seed" -o "$IMAGE" | awk -v seed="$seed" '
            /"list":true/ {
                name = $0
                sub(/^.*"name":"/, "", name)
                sub(/".*$/, "", name)
                names[++lists] = name
                count[name] = split($0, rows, /\{"x":/) - 1
                for (i = 1; i <= count[name]; i++) {
                    row = rows[i + 1]
                    gsub(/"[a-z]":|[]}{].*$/, "", row)
                    gsub(/,/, " ", row)
                    row_of[name, i] = row
                }
            }
            END {
                for (k = 1; k <= lists; k++) {
                    name = names[k]
                    if (name ~ /shapes$/) continue
                    shapes = title = name
                    paired = sub(/roots$/, "shapes", shapes)
                    sub(/_?roots$/, "", title)
                    print (title == "" ? "hairs" : title) " " seed
                    for (i = 1; i <= count[name]; i++)
                        print row_of[name, i] (paired ? " " row_of[shapes, i] : "")
                }
            }'
    done >"$DEST/$table"
done

mkdir -p "$DEST/skin"
for source in "$SOURCES"/skin/*.ips; do
    name="$(basename "$source" .ips)"
    # A file without an asset is a material library. The programs that import it contain it.
    grep -q '^asset ' "$source" || continue
    "$IPC" "$source" -o "$DEST/skin/$name.iprop" >/dev/null
    echo "compiled skin/$name.ips"
done
# The scalp shares the hairline and the part with the hair programs, and a shaved beard shares
# the borders of the beards.
cat "$SOURCES"/skin/*.ips "$SOURCES/hair/layout.ips" "$SOURCES/hair/face.ips" | shasum -a 256 | cut -d ' ' -f 1 >"$DEST/skin/sources.sha256"

mkdir -p "$DEST/makeup"
for source in "$SOURCES"/makeup/*.ips; do
    name="$(basename "$source" .ips)"
    "$IPC" "$source" -o "$DEST/makeup/$name.iprop" >/dev/null
    echo "compiled makeup/$name.ips"
done
# The makeup shares the tones of the skin.
cat "$SOURCES"/makeup/*.ips "$SOURCES/skin/skin.ips" | shasum -a 256 | cut -d ' ' -f 1 >"$DEST/makeup/sources.sha256"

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
