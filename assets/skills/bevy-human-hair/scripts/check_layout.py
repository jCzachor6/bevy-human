#!/usr/bin/env python3
"""Check a compiled hair program in a few seconds, before any Rust is built, and draw its guides.

    ipc my_style.ips -o my_style.iprop
    python3 check_layout.py my_style.iprop --png my_style.png

It runs the program with `ipgen` of the Infinite Props SDK over several seeds and the ends of
`length`, `fullness`, `curl` and `temples`. It applies the rules of `GuideLayout::new` and those tests of
`bevy_human_hair` that need no head. The picture shows the guides on the standard head of the
programs from the front, the left side and the back. The gray lines are the eyes, the chin and the
top of the shoulders. A hole that you see there is a hole in the hair.

It does not replace the tests of the repository: they put the style on five real heads.
"""
import argparse, json, math, os, shutil, struct, subprocess, sys, tempfile, zlib

SEEDS = (1, 2, 3, 1289981416)
# `hairline.ips` adds up to 660 guides, and its IDs start here.
MOST_GUIDES, FIRST_FOREIGN_ID = 6144 - 660, 4194304
# The eyes, the chin and the top of the shoulders of an average woman, in head widths of 14 cm.
LINES = (-0.14, -0.87, -1.33)


def run(ipgen, program, seed, **inputs):
    """The lists of points of one run."""
    command = [ipgen, program, "--seed", str(seed)]
    for name, value in inputs.items():
        command += ["--uniform", f"{name}={value}"]
    with tempfile.TemporaryDirectory() as folder:
        done = subprocess.run(command + ["-o", os.path.join(folder, "map.png")], capture_output=True, text=True)
    if done.returncode:
        sys.exit(done.stderr.strip() or "ipgen failed")
    # A number that is not finite comes as null.
    number = lambda value: math.nan if value is None else value
    lists = {}
    for output in json.loads(done.stdout)["outputs"]:
        if output.get("list") and output["kind"] == "point":
            lists[output["name"]] = [(number(p["x"]), number(p["y"])) for p in output["values"]]
    return lists


def problems(lists):
    """The first problems that `GuideLayout::new` would name."""
    found = []
    for name in ("roots", "groups", "ranges", "shape", "path", "profile"):
        if name not in lists:
            return [f"the list `{name}` is missing"]
    count, knots = len(lists["roots"]), len(lists["path"])
    for name in ("groups", "ranges", "shape", "ties"):
        if name in lists and len(lists[name]) != count:
            found.append(f"`{name}` has {len(lists[name])} rows for {count} guides")
    if len(lists["profile"]) != knots:
        found.append(f"`profile` has {len(lists['profile'])} rows for {knots} knots")
    if not 1 <= count <= MOST_GUIDES:
        found.append(f"{count} guides, at most {MOST_GUIDES} beside those of the hairline")
    if found:
        return found
    ids, following, bundles = set(), 0, {}
    for i in range(count):
        (u, v), (ident, _), (first, size), (layer, tile) = (lists[n][i] for n in ("roots", "groups", "ranges", "shape"))
        def bad(text):
            found.append(f"guide {i} (ID {ident:.0f}) {text}")
        if ident in ids:
            bad("repeats an ID")
        ids.add(ident)
        if not 0 <= ident < FIRST_FOREIGN_ID:
            bad(f"has an ID outside 0 to {FIRST_FOREIGN_ID - 1}")
        if not (0 <= u <= 1 and 0 <= v <= 1):
            bad(f"has a root outside the chart: {u}, {v}")
        if layer not in (0, 1, 2, 3):
            bad(f"has the layer {layer}, not 0 to 3")
        if tile not in range(12):
            bad(f"has the tile {tile}, not 0 to 11")
        if not 2 <= size <= 64:
            bad(f"has {size:.0f} knots, not 2 to 64")
        if first != following:
            bad(f"starts at knot {first:.0f}, and the guide before it ends at {following}")
        following = int(first + size)
        own = list(zip(lists["path"][int(first):following], lists["profile"][int(first):following]))
        if len(own) != size:
            bad("has knots past the end of the list")
            break
        values = [value for knot in own for pair in knot for value in pair]
        if not all(map(math.isfinite, values)):
            bad("has a knot that is not a number: look for a division by zero or a root of a negative number")
        elif any(not 0 <= width <= 1 for _, (_, width) in own) or max(map(abs, values)) > 10:
            bad("has a width outside 0 to 1, or a knot more than 10 head widths away")
        elif own[0][0] != (0, 0) or own[0][1][0] != 0:
            bad("does not start at its root: the first knot is {0, 0} with the lift 0")
        bundle, tie = lists["ties"][i] if "ties" in lists else (0, 0)
        if bundle:
            if tie < 2 or tie + 1 >= size:
                bad(f"has its tie at knot {tie:.0f} of {size:.0f}: 2 before it and 1 after it")
            if bundles.setdefault(bundle, [tie, 0])[0] != tie:
                bad("has its tie at another knot than its bundle")
            bundles[bundle][1] = max(bundles[bundle][1], size)
        if len(found) > 5:
            return found
    if following != knots:
        found.append(f"{knots - following} knots belong to no guide")
    bands = lists.get("bands", [])
    if len(bundles) > 8 or len(bands) > 8:
        found.append("more than 8 bundles or bands")
    for bundle, knot in bands:
        tie, longest = bundles.get(bundle, (1, 0))
        if not tie <= knot < longest - 1:
            found.append(f"the band at knot {knot:.0f} lies outside its bundle {bundle:.0f}")
    return found


def curves(lists):
    """The guides as points on the standard head, in head widths: +X left of the human, +Y up, +Z front."""
    drawn = []
    for (u, v), (first, size), (layer, _) in zip(lists["roots"], lists["ranges"], lists["shape"]):
        sx, sz, down, up = math.sin(math.tau * u), math.cos(math.tau * u), math.sin(math.pi * v), math.cos(math.pi * v)
        root, points = (0.5 * sx * down, 0.64 * up, 0.64 * sz * down), []
        span = slice(int(first), int(first + size))
        for (across, along), (lift, width) in zip(lists["path"][span], lists["profile"][span]):
            points.append((root[0] + across * sz + along * sx * up + lift * sx * down, root[1] - along * down + lift * up,
                           root[2] - across * sx + along * sz * up + lift * sz * down, width))
        drawn.append((int(layer), points))
    return drawn


def reach(guides):
    return max(sum(math.dist(a[:3], b[:3]) for a, b in zip(points, points[1:])) for _, points in guides)


def area(lists):
    return sum(width for _, width in lists["profile"])


def draw(guides, path):
    """Three views side by side, back to front."""
    wide, high, scale, top = 520, 760, 230.0, 1.05
    longest = min(point[1] for _, points in guides for point in points)
    scale = min(scale, (high - 20) / (top - min(longest, -1.3)))
    image = bytearray(b"\xf4\xf3\xf0" * (3 * wide * high))
    def fill(x, y, half, color, view):
        left, right = max(0, int(x - half)), min(wide, int(x + half) + 1)
        if 0 <= y < high and left < right:
            at = 3 * (int(y) * 3 * wide + view * wide)
            image[at + 3 * left:at + 3 * right] = bytes(color) * (right - left)
    # What lies to the right in the picture and toward the viewer, for each view.
    views = (lambda p: (p[0], p[2])), (lambda p: (-p[2], p[0])), (lambda p: (-p[0], -p[2]))
    for view, turn in enumerate(views):
        parts = []
        for n, (layer, points) in enumerate(guides):
            tone = 0.75 + 0.25 * math.sin(n * 12.9898)
            for a, b in zip(points, points[1:]):
                (ax, az), (bx, bz) = turn(a), turn(b)
                parts.append(((az + bz) / 2, ax, a[1], bx, b[1], (a[3] + b[3]) / 2, layer, tone))
        parts.sort(key=lambda part: part[0])
        head = 0.5 if view != 1 else 0.64
        def skull():
            for row in range(high):
                y = top - row / scale
                if abs(y) < 0.64:
                    fill(wide / 2, row, scale * head * math.sqrt(1 - (y / 0.64) ** 2), (226, 192, 170), view)
            for line in LINES:
                fill(wide / 2, (top - line) * scale, wide, (190, 190, 190), view)
        behind = True
        for depth, ax, ay, bx, by, width, layer, tone in parts:
            if behind and depth > 0:
                skull()
                behind = False
            light = tone * (0.55 + 0.45 * min(1.0, max(0.0, (depth + 0.6) / 1.4)))
            base = ((96, 60, 40), (150, 96, 58), (178, 122, 78), (60, 90, 150))[layer]
            color = tuple(int(min(255, 1.25 * c * light)) for c in base)
            steps = max(1, int(scale * abs(by - ay)), int(scale * abs(bx - ax) / 2))
            for k in range(steps + 1):
                t = k / steps
                fill(wide / 2 + scale * (ax + (bx - ax) * t), (top - ay - (by - ay) * t) * scale, max(0.4, 0.8 * scale * width), color, view)
    rows = b"".join(b"\0" + image[9 * wide * y:9 * wide * (y + 1)] for y in range(high))
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    with open(path, "wb") as file:
        file.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 3 * wide, high, 8, 2, 0, 0, 0))
                   + chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0], formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("program", help="the compiled program of a style (.iprop)")
    parser.add_argument("--ipgen", default=os.path.join(os.environ["IPROP_SDK"], "bin", "ipgen") if "IPROP_SDK" in os.environ else "ipgen",
                        help="the runner of the SDK (default: $IPROP_SDK/bin/ipgen, or ipgen on the path)")
    parser.add_argument("--png", help="write a picture of the guides")
    parser.add_argument("--seed", type=int, default=SEEDS[-1], help="the seed of the picture")
    for name, normal in (("length", 1.0), ("fullness", 1.0)):
        parser.add_argument(f"--{name}", type=float, default=normal, help=f"the {name} of the picture")
    parser.add_argument("--curl", type=float, help="the curl of the picture (default: that of the program)")
    given = parser.parse_args()
    if not (shutil.which(given.ipgen) or os.path.isfile(given.ipgen)):
        sys.exit(f"no {given.ipgen}: set IPROP_SDK to the folder of the SDK, or give --ipgen")
    own = {} if given.curl is None else {"curl": given.curl}
    normal = run(given.ipgen, given.program, given.seed, length=given.length, fullness=given.fullness, **own)
    if given.png and not problems(normal):
        draw(curves(normal), given.png)
        print(f"wrote {given.png}")
    failed = []
    def check(good, text):
        if not good:
            failed.append(text)
            print("FAIL", text)
    ties = lambda lists: (sorted({tie for tie in lists.get("ties", []) if tie[0]}), lists.get("bands", []))
    plain = {}
    for seed in SEEDS:
        plain[seed] = run(given.ipgen, given.program, seed)
        for problem in problems(plain[seed]):
            check(False, f"seed {seed}: {problem}")
        if failed:
            sys.exit(1)
        for length in (0.7, 1.3):
            for fullness in (0.6, 1.4):
                for curl, temples in ((0.0, 0.18), (1.0, 1.0)):
                    more = run(given.ipgen, given.program, seed, length=length, fullness=fullness, curl=curl, temples=temples)
                    what = f"seed {seed}, length {length}, fullness {fullness}, curl {curl}, temples {temples}"
                    for problem in problems(more)[:2]:
                        check(False, f"{what}: {problem}")
                    check(ties(more) == ties(plain[SEEDS[0]]), f"{what}: other ties or bands. They belong to the style")
    seed = SEEDS[-1]
    first = plain[seed]
    check(first == run(given.ipgen, given.program, seed), "two runs of one seed differ")
    check(all(first != plain[other] for other in SEEDS[:-1]), "two seeds give the same hair")
    span = [reach(curves(run(given.ipgen, given.program, seed, length=length))) for length in (0.7, 1.3)]
    check(span[1] > 1.15 * span[0], f"`length` does little: the longest guide has {span[0]:.2f} and {span[1]:.2f} head widths at 0.7 and 1.3")
    full = [area(run(given.ipgen, given.program, seed, fullness=fullness)) for fullness in (0.6, 1.4)]
    check(full[1] > 1.15 * full[0], f"`fullness` does little: the widths add up to {full[0]:.1f} and {full[1]:.1f} at 0.6 and 1.4")
    for seed in SEEDS:
        guides = [(points, tie) for (_, points), tie in zip(curves(plain[seed]), plain[seed].get("ties", [(0, 0)] * len(plain[seed]["roots"])))]
        sides = [sum(1 for points, tie in guides for k, p in enumerate(points) if p[0] * side > 0.13 and not (tie[0] and k >= tie[1])) for side in (1, -1)]
        check(0.6 < sides[0] / max(1, sides[1]) < 1.7, f"seed {seed}: one side has {sides[0]} knots and the other {sides[1]}")
    layers = [sum(1 for layer, _ in first["shape"] if layer == k) for k in range(4)]
    lowest = min(point[1] for _, points in curves(first) for point in points)
    print(f"{len(first['roots'])} guides (bed {layers[0]}, locks {layers[1]}, wisps {layers[2]}, single hairs {layers[3]}), "
          f"{len(first['path'])} knots, longest {reach(curves(first)):.2f} head widths, lowest at {lowest:.2f}")
    if failed:
        sys.exit(1)
    print("ok: the layout is sound. Now build the crate, run its tests and look at a render")


if __name__ == "__main__":
    main()
