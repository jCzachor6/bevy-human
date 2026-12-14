#!/bin/sh
# Make the ZIP of the asset packages for a release.
#
#   scripts/zip-packs.sh <version> [<output folder>]
#
# The file bevy-human-packs-<version>.zip holds LICENSE-ASSETS.md and the folder
# packs/ with every package of assets/packs. Extract it into the assets folder of a
# game: the packages are then in assets/packs. The file list is sorted and the file
# times are fixed: the same packages and the same zip program give the same ZIP.
# The script also writes the SHA-256 of the ZIP to <name>.sha256.
set -eu

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
    echo "usage: scripts/zip-packs.sh <version> [<output folder>]" >&2
    exit 2
fi
version="$1"
case "$version" in
    *[!0-9A-Za-z.+-]* | "") echo "invalid version: $version" >&2; exit 2 ;;
esac
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${2:-.}"
out=$(cd "${2:-.}" && pwd)
name="bevy-human-packs-$version.zip"
if [ -e "$out/$name" ]; then
    echo "$out/$name exists" >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$root/assets/LICENSE-ASSETS.md" "$work/"
cp -R "$root/assets/packs" "$work/packs"
find "$work" -name .DS_Store -delete
find "$work" -exec touch -t 202001010000 {} +
(cd "$work" && find LICENSE-ASSETS.md packs -type f | LC_ALL=C sort | zip -X -q -@ "$name")
mv "$work/$name" "$out/$name"

if command -v sha256sum >/dev/null 2>&1; then
    (cd "$out" && sha256sum "$name" > "$name.sha256")
else
    (cd "$out" && shasum -a 256 "$name" > "$name.sha256")
fi
echo "$out/$name"
cat "$out/$name.sha256"
