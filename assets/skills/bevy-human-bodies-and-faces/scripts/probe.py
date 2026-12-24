#!/usr/bin/env python3
"""Tell what a modifier moves, how far and in which direction, without a picture.

    probe.py [--tool human_tool] [--packages assets/packs] [--gender 0.05] [--value 1.0] NAME...

Example: probe.py 'eyes/l-eye-corner1-down|up' sculpt/cheekbone

The places are millimeters from the middle of the left eye of the human (`beside` is away from the
nose), and the height above the floor. The program writes no file that stays.
"""
import argparse, json, pathlib, struct, subprocess, sys, tempfile

PACKAGE = {"id": "human.core", "revision": "hm08-v1"}
PARTS = ("eyes", "lashes", "eyebrows", "teeth", "tongue")


def meshes(options, modifiers, eyes):
    """The points of each mesh of a naked, static human."""
    recipe = {
        "format": "bevy-human", "packages": [PACKAGE], "model": "human.core/models/hm08",
        "body": {"gender": options.gender, "age": 0.55}, "modifiers": modifiers,
        "geometry": {"subdivision": 0},
        "surface": {"material": "human.core/materials/skin-default"},
        "face": {part: {"enabled": eyes and part == "eyes"} for part in PARTS},
    }
    with tempfile.TemporaryDirectory() as folder:
        source, target = pathlib.Path(folder, "a.human.json"), pathlib.Path(folder, "a.glb")
        source.write_text(json.dumps(recipe))
        run = subprocess.run(
            [*options.tool.split(), "export-glb", "--static", str(source),
             "--package-root", options.packages, "--output", str(target)],
            capture_output=True, text=True)
        if run.returncode:
            sys.exit(run.stderr.strip())
        data = target.read_bytes()
    size = struct.unpack_from("<I", data, 12)[0]
    document, start = json.loads(data[20:20 + size]), 28 + size
    found = {}
    for node in document["nodes"]:
        if "mesh" not in node:
            continue
        primitive = document["meshes"][node["mesh"]]["primitives"][0]
        accessor = document["accessors"][primitive["attributes"]["POSITION"]]
        view = document["bufferViews"][accessor["bufferView"]]
        at = start + view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        values = struct.unpack_from(f"<{3 * accessor['count']}f", data, at)
        found[node["name"]] = [values[i:i + 3] for i in range(0, len(values), 3)]
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="+")
    parser.add_argument("--tool", default="human_tool")
    parser.add_argument("--packages", default="assets/packs")
    parser.add_argument("--gender", type=float, default=0.05)
    parser.add_argument("--value", type=float, default=1.0)
    options = parser.parse_args()
    first = meshes(options, {}, True)
    eye = [p for p in next(v for k, v in first.items() if k.endswith("eyes")) if p[0] > 0]
    middle = [(min(p[i] for p in eye) + max(p[i] for p in eye)) / 2 for i in range(3)]
    before = meshes(options, {}, False)["mesh.body"]
    print(f"the eyes are {2000 * middle[0]:.0f} mm apart and {1000 * middle[1]:.0f} mm above the floor")
    for name in options.names:
        after = meshes(options, {name: options.value}, False)["mesh.body"]
        moved = [([b - a for a, b in zip(p, q)], p) for p, q in zip(before, after)]
        ways = [(sum(c * c for c in d) ** 0.5, d, p) for d, p in moved]
        # The left half: most modifiers move both sides as mirror images.
        ways = [w for w in ways if w[2][0] >= 0 and w[0] > 1e-5] or [w for w in ways if w[0] > 1e-5]
        if not ways:
            print(f"{name}: moves nothing")
            continue
        far, _, place = max(ways)
        total = sum(w[0] for w in ways)
        mean = [1000 * sum(w[0] * w[1][i] for w in ways) / total for i in range(3)]
        words = [f"{abs(v):.1f} mm {plus if v > 0 else minus}" for v, plus, minus in
                 zip(mean, ("outward", "up", "forward"), ("inward", "down", "back")) if abs(v) >= 0.3]
        print(f"{name} at {options.value:g}: up to {1000 * far:.1f} mm, most {1000 * (place[0] - middle[0]):+.0f} mm beside and "
              f"{1000 * (place[1] - middle[1]):+.0f} mm above the eye ({1000 * place[1]:.0f} mm above the floor); "
              f"on the mean {', '.join(words) or 'wider or narrower on the spot'}")


main()
