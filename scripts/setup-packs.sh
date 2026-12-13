#!/bin/sh
# Make the native asset packages that the example recipes use.
#
#   scripts/setup-packs.sh [--ual <Universal Animation Library folder>] [--packs <folder>]
#
# The script downloads the MakeHuman II repository at the pinned commit and the
# MakeHuman CC0 system assets archive (268 MB). It then runs the import commands.
# The Universal Animation Library is not downloaded. Without --ual, the script
# makes the body, wardrobe, and hair packages only (no rig, no animation).
#
# Environment:
#   HUMAN_TOOL   command that runs the tool. In a checkout, use the local
#                importer with Cargo. Elsewhere, use the installed human_tool.
#   HUMAN_SOURCES  folder for the downloaded sources. Default: assets/sources
set -eu

packs="assets/packs"
ual=""
while [ $# -gt 0 ]; do
    case "$1" in
        --ual) ual="$2"; shift 2 ;;
        --packs) packs="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done
sources="${HUMAN_SOURCES:-assets/sources}"

if [ -z "${HUMAN_TOOL:-}" ]; then
    # The hair selection needs the parser that accepts a material after "verts 0".
    if [ -f crates/human_tool/Cargo.toml ] && command -v cargo >/dev/null 2>&1; then
        HUMAN_TOOL="cargo run --release --locked -p human_tool --"
    else
        HUMAN_TOOL="human_tool"
    fi
fi

mh_commit="4f00e666181d086b9e5717eb222e6388a7631920"
zip_sha="b542127a8e25547c7c29c19f2d1d2adb9a664c80396ecd694095dbc8028a0107"
core="$packs/mh2.core/4f00e666-hm08-v2"
wardrobe="$packs/human.wardrobe/system-20240414-hm08-v3"
hair="$packs/human.hair/system-20240414-hm08-v1"
ual_pack="$packs/ual.core/desktop-ual1-v2"

mkdir -p "$sources" "$packs"

if [ -d "$core" ]; then
    echo "mh2.core: present"
else
    if [ ! -d "$sources/makehuman2/.git" ]; then
        git init -q "$sources/makehuman2"
        git -C "$sources/makehuman2" remote add origin https://github.com/makehumancommunity/makehuman2.git
    fi
    git -C "$sources/makehuman2" fetch -q --depth 1 origin "$mh_commit"
    git -C "$sources/makehuman2" checkout -q FETCH_HEAD
    $HUMAN_TOOL import --source "$sources/makehuman2" --base hm08 --output "$core"
fi

if [ ! -d "$wardrobe" ] || [ ! -d "$hair" ]; then
    zip="$sources/makehuman_system_assets_cc0.zip"
    if [ ! -f "$zip" ]; then
        curl -fL --output "$zip" https://files.makehumancommunity.org/asset_packs/makehuman_system_assets/makehuman_system_assets_cc0.zip
    fi
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$zip" | cut -d' ' -f1)
    else
        actual=$(shasum -a 256 "$zip" | cut -d' ' -f1)
    fi
    if [ "$actual" != "$zip_sha" ]; then
        echo "the archive $zip has an incorrect SHA-256: $actual" >&2
        exit 1
    fi
    if [ ! -f "$sources/system-cc0/LICENSE.ASSETS.md" ]; then
        mkdir -p "$sources/system-cc0"
        curl -fL --output "$sources/system-cc0/LICENSE.ASSETS.md" \
            https://raw.githubusercontent.com/makehumancommunity/makehuman/a8bc2d54ff0ac92e78ff71431b1023eda42bf482/LICENSE.ASSETS.md
    fi
fi

if [ -d "$wardrobe" ]; then
    echo "human.wardrobe: present"
else
    unzip -qn "$zip" 'clothes/male_casualsuit04/*' 'clothes/male_casualsuit05/*' \
            'hair/short01/*' 'hair/afro01/*' 'proxymeshes/male_generic/*' \
            -d "$sources/system-cc0"
    $HUMAN_TOOL import-attachments --source "$sources/system-cc0" \
        --base-package "$core/manifest.human.pack.json" --output "$wardrobe"
fi

if [ -d "$hair" ]; then
    echo "human.hair: present"
else
    unzip -qn "$zip" 'hair/ponytail01/*' 'hair/long01/*' 'hair/braid01/*' -d "$sources/system-cc0"
    $HUMAN_TOOL import-attachments --source "$sources/system-cc0" \
        --manifest "$(dirname "$0")/../crates/human_assets/import/hair-hm08.json" \
        --base-package "$core/manifest.human.pack.json" --output "$hair"
fi

if [ -d "$ual_pack" ]; then
    echo "ual.core: present"
elif [ -n "$ual" ]; then
    $HUMAN_TOOL import-ual --source "$ual" --output "$ual_pack"
else
    echo "ual.core: not made. Give --ual <folder> for the rig and the animations."
fi

echo "Packages are in $packs"
