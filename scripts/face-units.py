#!/usr/bin/env python3
"""Writes the face units and the expressions of the package `human.core`.

  python3 scripts/face-units.py          write them and renew the digests of the package
  python3 scripts/face-units.py --check  say whether the package is up to date

A unit moves joints of the face, in millimeters and degrees on a face of the usual size. `x` runs to the left side of the
character, `y` up and `z` to the front. A turn is an axis times an angle. The joints are those of
`crates/human_core/src/profile/hm08/mimic.rs`. The units of the eyes, the lids and the tongue keep the channels that came from
MakeHuman. Run `cargo test -p human_assets --all-features --test expressions -- --include-ignored` after a change.
"""
import hashlib
import json
import math
import pathlib
import sys

PACKAGE = pathlib.Path(__file__).resolve().parents[1] / "assets/packs/human.core/hm08-v1"
KEPT = {
    side + name
    for side in ("Left", "Right")
    for name in ("Eyeturn", "EyeVertical", "UpperLidClosed", "LowerLidUp")
} | {"TongueHorizontal", "TongueOut", "TonguePointVertical", "TongueUshape", "TongueVertical"}


def J(bone, move=(0, 0, 0), turn=(0, 0, 0), size=(1, 1, 1)):
    return (bone, move, turn, size)


def mirror(channel):
    bone, (x, y, z), (a, b, c), size = channel
    bone = bone[:-2] + "_r" if bone.endswith("_l") else bone
    return (bone, (-x, y, z), (a, -b, -c), size)


def both(channels):
    """The channels of the left side and their mirror images. A joint in the middle has one channel."""
    out = []
    for channel in channels:
        out.append(channel)
        if channel[0].endswith("_l"):
            out.append(mirror(channel))
    return out


def written(channel):
    """A channel as the package has it: a quaternion and meters."""
    bone, move, turn, size = channel
    out = {"bone": bone}
    angle = math.sqrt(sum(v * v for v in turn))
    if angle > 0:
        half = math.radians(angle) / 2
        share = math.sin(half) / angle
        out["rotation"] = [round(v * share, 7) for v in turn] + [round(math.cos(half), 7)]
    if any(move):
        out["translation"] = [round(v / 1000, 7) for v in move]
    if tuple(size) != (1, 1, 1):
        out["scale"] = list(size)
    return out


units = []


def unit(name, group, plus=(), minus=()):
    units.append({
        "id": name, "group": group, "min": -1.0, "max": 1.0,
        "positive": [written(c) for c in plus], "reverse": [written(c) for c in minus],
    })


def pair(name, group, plus=(), minus=()):
    unit("Left" + name, group, plus, minus)
    unit("Right" + name, group, [mirror(c) for c in plus], [mirror(c) for c in minus])


# jaw
unit("JawDrop","jaw", [J("jaw",turn=(20,0,0))]+both([
    J("lip_corner_l",(-2.6,-10.5,-6.0),(9,0,0)),
    J("lip_upper_l",(-.3,-1.6,-.8)), J("lip_upper",(0,-.8,-.4)),
    J("jowl_l",(-1.2,-9.5,-5.5),(9,0,0)), J("cheek_l",(-.3,-1.8,-.6)), J("sneer_l",(0,-.6,-.2)),
    J("lip_lower_l",(0,1.0,-.6)), J("lip_lower",(0,.9,-.5)),
]))
unit("JawForward","jaw",[J("jaw",(0,.6,5.0),(-2,0,0))]+both([
    J("lip_corner_l",(0,.2,1.8)), J("jowl_l",(0,.3,2.2)), J("lip_upper_l",(0,.2,.4)), J("lip_upper",(0,.3,.5))]),
    [J("jaw",(0,-.3,-3.5),(1.5,0,0))]+both([J("lip_corner_l",(0,-.1,-1.2)), J("jowl_l",(0,-.1,-1.6))]))
side=[J("jaw",(3.0,0,0),(0,4.0,0)), J("lip_corner_l",(2.8,-.3,-.6)), J("lip_corner_r",(2.8,.3,.6)), J("jowl_l",(3.2,0,-.6)), J("jowl_r",(3.2,0,.6)),
      J("lip_upper",(.6,0,.4)), J("lip_upper_l",(.7,0,.3)), J("lip_upper_r",(.7,0,1.1))]
unit("JawSide","jaw",side,[mirror(c) if c[0][-2:] in("_l","_r") else (c[0],(-c[1][0],c[1][1],c[1][2]),(c[2][0],-c[2][1],-c[2][2]),c[3]) for c in side])

# the corners of the mouth: up and out as in a smile, or down
pair("SmileCorner","mouth",[
    J("lip_corner_l",(8.0,7.0,-7.0),(0,16,16),(1.1,.9,1)),
    J("lip_upper_l",(3.6,2.2,-3.3),(3,8,8),(1.14,.84,.88)), J("lip_upper",(0,.1,-1.3),(1.5,0,0),(1.06,.91,.94)),
    J("lip_lower_l",(3.4,2.2,-3.0),(-2,8,8),(1.14,.80,.86)), J("lip_lower",(0,.1,-1.2),(0,0,0),(1.06,.89,.93)),
    J("jowl_l",(4.0,4.6,-.6),(0,4,4)), J("cheek_l",(1.2,3.4,2.2),(-5,0,0)), J("sneer_l",(1.6,1.6,.6)),
    J("nostril_l",(.9,.3,-.3)), J("nose",(0,-.3,-.2)), J("chin",(0,.2,-.2)),
],[
    J("lip_corner_l",(.6,-5.5,-1.2),(0,0,-12)),
    J("lip_upper_l",(.2,-1.6,-.2),(0,0,-6)), J("lip_lower_l",(.4,-1.8,-.2),(0,0,-6)),
    J("jowl_l",(.8,-4.0,.8)), J("cheek_l",(0,-.8,-.4)), J("sneer_l",(0,-.6,-.3)),
])
# the way from a small smile to a wide one: the corner goes further up and around the teeth, both lips draw
# back from the teeth, and the cheek gets round over the fold beside the mouth
pair("SmileWide","mouth",[
    J("lip_corner_l",(.6,3.8,.4),(0,0,0),(1,.70,1)), J("lip_upper_l",(.6,.2,-.2),(0,0,0),(1,1.02,1.04)), J("lip_upper",(0,.6,-.1),(0,0,0),(1,1.04,1.04)),
    J("lip_lower_l",(.8,-.4,-.4),(0,0,0),(1,.94,1)), J("lip_lower",(0,-.4,-.2),(0,0,0),(1,.95,1)),
    J("cheek_l",(-.2,.8,2.6)), J("sneer_l",(.6,.8,-.9)), J("jowl_l",(1.4,3.0,-2.0)), J("nostril_l",(.4,.2,0)),
])
# the corners: to the side, or to the middle
pair("LipStretch","mouth",[
    J("lip_corner_l",(6.5,-1.0,-6.0),(0,14,-2)), J("lip_upper_l",(2.6,-.2,-2.2),(2,6,0),(1.1,.88,.92)), J("lip_lower_l",(2.6,-.2,-2.2),(-2,6,0),(1.1,.88,.92)),
    J("lip_upper",(0,0,-.7),(1,0,0),(1.05,.93,.96)), J("lip_lower",(0,0,-.7),(-1,0,0),(1.05,.93,.96)),
    J("jowl_l",(3.8,-1.2,-.8),(0,4,0)), J("cheek_l",(.6,-.2,.2)), J("sneer_l",(.6,-.4,-.2)), J("nostril_l",(.4,0,0)),
],[
    J("lip_corner_l",(-6.5,.2,4.6),(0,-14,0)), J("lip_upper_l",(-2.2,.2,2.6),(0,-4,0),(.88,1.05,1.08)), J("lip_lower_l",(-2.2,-.2,2.6),(0,-4,0),(.88,1.05,1.08)),
    J("lip_upper",(0,.1,1.6),(0,0,0),(.95,1.03,1.04)), J("lip_lower",(0,-.1,1.6),(0,0,0),(.95,1.03,1.04)),
    J("jowl_l",(-2.6,0,-.6)), J("cheek_l",(-.4,-.4,-.4)),
])
# each lip alone
pair("UpperLipUp","mouth",[
    J("lip_upper_l",(.3,5.0,-.6),(4,0,2),(1,.86,.95)), J("lip_upper",(0,2.4,-.5),(2,0,0),(1,.93,.96)),
    J("lip_corner_l",(.3,1.2,-.2),(0,0,3)), J("sneer_l",(.6,3.0,1.0)), J("cheek_l",(.2,1.0,.6)), J("nostril_l",(.8,1.0,.1)), J("nose",(0,.1,0)),
],[
    J("lip_upper_l",(0,-2.6,.2)), J("lip_upper",(0,-1.4,.2)), J("sneer_l",(0,-.8,-.4)), J("nose",(0,-.5,0)), J("nostril_l",(-.2,-.5,0)),
])
unit("LowerLipDown","mouth",both([
    J("lip_lower",(0,-5.0,-1.2),(-6,0,0),(1.03,.9,.96)), J("lip_lower_l",(.5,-4.6,-1.4),(-5,0,-3),(1.03,.9,.95)),
    J("lip_corner_l",(.3,-.7,-.3)), J("chin",(0,-.8,-.4)), J("jowl_l",(.3,-1.0,0)),
]),both([
    J("lip_lower",(0,2.4,-.5),(0,0,0),(1,.97,.96)), J("lip_lower_l",(.3,5.0,-.6),(0,0,2),(1,.95,.95)), J("lip_corner_l",(.3,1.2,-.2)), J("chin",(0,1.6,.4)), J("jowl_l",(0,1.4,0)),
]))
# both lips
unit("LipsForward","mouth",both([
    J("lip_upper",(0,.3,2.6),(-3,0,0),(1,1.04,1.03)), J("lip_upper_l",(-.6,.4,4.6),(-5,-6,0),(1,1.08,1.05)),
    J("lip_lower",(0,-.3,2.6),(3,0,0),(1,1.04,1.03)), J("lip_lower_l",(-.6,-.4,4.6),(5,-6,0),(1,1.08,1.05)),
    J("lip_corner_l",(-2.2,0,3.6),(0,-10,0)), J("jowl_l",(-1.4,0,.4)), J("nose",(0,-.4,.2)),
]),both([
    J("lip_upper",(0,0,-.35),(0,0,0),(1,.97,.80)), J("lip_upper_l",(0,0,-.7),(0,0,0),(1,.94,.64)),
    J("lip_lower",(0,0,-.35),(0,0,0),(1,.97,.80)), J("lip_lower_l",(0,0,-.7),(0,0,0),(1,.94,.64)),
    J("lip_corner_l",(0,0,-.8),(0,0,0),(1,1,.8)), J("chin",(0,0,-.3)),
]))
unit("LipsPress","mouth",both([
    J("lip_upper",(0,-.2,-.5),(3,0,0),(1.02,.60,.84)), J("lip_upper_l",(.4,-.2,-.45),(3,0,0),(1.02,.62,.84)),
    J("lip_lower",(0,.2,-.5),(-3,0,0),(1.02,.60,.84)), J("lip_lower_l",(.4,.2,-.45),(-3,0,0),(1.02,.62,.84)),
    J("lip_corner_l",(.8,-.2,-1.0),(0,0,0),(1,.8,1)), J("chin",(0,1.4,.8)), J("jowl_l",(.8,.2,1.0)),
]),both([
    J("lip_upper",(0,.6,.4),(0,0,0),(1,1.06,1.04)), J("lip_lower",(0,-.6,.4),(0,0,0),(1,1.06,1.04)),
    J("lip_upper_l",(0,.5,.35),(0,0,0),(1,1.06,1.04)), J("lip_lower_l",(0,-.5,.35),(0,0,0),(1,1.06,1.04)),
]))
unit("LowerLipOut","mouth",both([
    J("lip_lower",(0,.6,2.6),(16,0,0),(1,1.1,1.04)), J("lip_lower_l",(0,.4,1.8),(12,0,0),(1,1.06,1.02)), J("chin",(0,.8,-.4)),
]),both([
    J("lip_lower",(0,.6,-3.0),(-22,0,0),(1,.75,.9)), J("lip_lower_l",(0,.4,-2.6),(-18,0,0),(1,.8,.9)), J("chin",(0,.4,.4)),
]))
unit("ChinUp","mouth",both([
    J("chin",(0,3.6,1.4),(-6,0,0)), J("lip_lower",(0,2.4,1.6),(6,0,0),(1,.96,1.04)), J("lip_lower_l",(0,1.8,1.0),(4,0,0)),
    J("lip_upper",(0,1.5,.8)), J("lip_upper_l",(0,1.0,.5)), J("lip_corner_l",(0,-.8,0)),
]))
unit("MouthSide","mouth",[J("lip_upper",(4,0,-.4),(0,4,0)), J("lip_lower",(4,0,-.4),(0,4,0)), J("lip_upper_l",(4,.2,-1.2)), J("lip_lower_l",(4,.2,-1.2)), J("lip_upper_r",(3.6,0,.8)), J("lip_lower_r",(3.6,0,.8)),
   J("lip_corner_l",(3.6,.6,-2.2)), J("lip_corner_r",(3.6,0,2.0)), J("jowl_l",(1.6,.4,.6)), J("jowl_r",(1.6,0,0)), J("nose",(.4,0,0))],
  [J("lip_upper",(-4,0,-.4),(0,-4,0)), J("lip_lower",(-4,0,-.4),(0,-4,0)), J("lip_upper_r",(-4,.2,-1.2)), J("lip_lower_r",(-4,.2,-1.2)), J("lip_upper_l",(-3.6,0,.8)), J("lip_lower_l",(-3.6,0,.8)),
   J("lip_corner_r",(-3.6,.6,-2.2)), J("lip_corner_l",(-3.6,0,2.0)), J("jowl_r",(-1.6,.4,.6)), J("jowl_l",(-1.6,0,0)), J("nose",(-.4,0,0))])
# cheeks and nose
unit("CheeksPuff","cheeks",both([J("jowl_l",(5.5,0,5.0)), J("cheek_l",(1.6,-.4,1.6)), J("lip_corner_l",(-1.0,0,1.6)), J("lip_upper",(0,0,1.8)), J("lip_lower",(0,0,1.8)), J("lip_upper_l",(0,0,2.0)), J("lip_lower_l",(0,0,2.0))]),
  both([J("jowl_l",(-5.0,0,-3.0)), J("cheek_l",(-1.4,-.4,-1.0)), J("lip_corner_l",(-1.4,0,.8))]))
pair("CheekUp","cheeks",[J("cheek_l",(-.3,4.4,2.6),(-7,0,0)), J("sneer_l",(.2,1.4,.8)), J("jowl_l",(.2,1.2,.2)), J("lip_corner_l",(.2,.6,0)), J("brow_outer_l",(0,-.8,0))],
  [J("cheek_l",(0,-2.4,-1.4),(3,0,0)), J("sneer_l",(0,-.6,-.3))])
unit("NoseWrinkler","nose",both([
    J("sneer_l",(.4,4.2,1.8),(-6,0,0)), J("nostril_l",(1.0,2.6,-.2)), J("nose",(0,.9,-.4)), J("lip_upper_l",(.2,2.6,.2)), J("lip_upper",(0,1.6,.2)),
    J("cheek_l",(-.4,1.8,1.0)), J("brow_inner_l",(-1.2,-2.2,.2)),
]))
unit("NostrilFlare","nose",both([J("nostril_l",(1.8,.4,.1),(0,0,0),(1.05,1.02,1))]),both([J("nostril_l",(-1.2,.2,0))]))
# brows
pair("InnerBrowUp","brows",[J("brow_inner_l",(-.6,6.2,.4),(0,0,-7)), J("brow_l",(-.2,2.2,.2),(0,0,-6))],[J("brow_inner_l",(-.6,-3.4,.6),(0,0,5)), J("brow_l",(0,-1.4,.3))])
pair("OuterBrowUp","brows",[J("brow_outer_l",(.6,5.6,-1.0),(0,0,4)), J("brow_l",(.2,5.2,-.2),(0,0,4)), J("brow_inner_l",(0,.8,0))],[J("brow_outer_l",(.2,-3.2,.2)), J("brow_l",(0,-2.0,.2))])
pair("BrowDown","brows",[J("brow_inner_l",(-4.8,-5.2,.8),(0,0,10)), J("brow_l",(-3.4,-4.6,.9),(0,0,9)), J("brow_outer_l",(-1.6,-1.0,.4),(0,0,3)), J("sneer_l",(-.2,.4,.2))],[J("brow_inner_l",(1.0,2.4,-.2)), J("brow_l",(.4,2.0,-.2)), J("brow_outer_l",(0,1.2,0))])


def B(name, value):
    return {"Left" + name: value, "Right" + name: value}


# The identifier, the name, the description, the units, and the units at half of the weight.
EXPRESSIONS = [
    ("angry", "Angry", "Lowered brows, narrow lids, pressed lips and wide nostrils.",
     {**B("BrowDown",1.0),"LipsPress":.9,**B("SmileCorner",-.3),"ChinUp":.2,**B("UpperLidClosed",-.22),**B("LowerLidUp",.6),"NostrilFlare":1.0,"NoseWrinkler":.3,**B("CheekUp",.15)}, None),
    ("smile", "Smile", "A wide smile that shows the teeth and lifts the cheeks and the lower lids. Half of its weight is a friendly smile with closed lips.",
     {**B("SmileCorner",.78),**B("SmileWide",.85),**B("UpperLipUp",.84),"LowerLipDown":.46,"JawDrop":.05,**B("CheekUp",.5),**B("LowerLidUp",.45),**B("OuterBrowUp",.12),**B("InnerBrowUp",.12)},
     {**B("SmileCorner",.36),**B("LipStretch",-.16),**B("UpperLipUp",.42),"LowerLipDown":-.56,"LipsForward":-.75,**B("CheekUp",.12),**B("LowerLidUp",.28)}),
    ("surprise", "Surprise", "Raised brows, wide eyes and a round, open mouth.",
     {"JawDrop":.45,**B("LipStretch",-.6),"LipsForward":.1,"LowerLipDown":-.3,**B("UpperLipUp",.2),**B("InnerBrowUp",1.0),**B("OuterBrowUp",.75),**B("UpperLidClosed",-.55),**B("LowerLidUp",-.2)}, None),
]


def pretty(value):
    return json.dumps(value, indent=2, ensure_ascii=False)


def seal(manifest):
    keys = ("id", "revision", "format_major", "generation_profile", "dependencies", "model_digests", "assets", "payloads")
    head = json.dumps([manifest[key] for key in keys], separators=(",", ":"), ensure_ascii=False)
    return list(hashlib.sha256(head.encode()).digest())


def package():
    """The files of the package that this script writes."""
    poses = json.loads((PACKAGE / "poses/hm08.json").read_text())
    kept = [own for own in poses["face"] if own["id"] in KEPT]
    poses["face"] = sorted(units + kept, key=lambda own: own["id"])
    order = lambda values: {key: round(value, 4) for key, value in sorted(values.items())}
    expressions = [
        {"id": "human.core/expressions/" + own, "name": name, "description": text, "units": order(full),
         **({"half": order(half)} if half else {})}
        for own, name, text, full, half in EXPRESSIONS
    ]
    catalog = json.loads((PACKAGE / "catalog.json").read_text())
    catalog["pose_sets"]["human.core/poses/hm08"]["face_units"] = {
        own["id"]: {"min": own["min"], "max": own["max"], "default": 0.0} for own in poses["face"]
    }
    catalog["expressions"] = {own["id"]: {"rigs": ["ual.core/rigs/ual1"]} for own in expressions}
    files = {"poses/hm08.json": ("pose_set", poses), "catalog.json": ("catalog", catalog)}
    for own in expressions:
        files["expressions/" + own["id"].rsplit("/", 1)[1] + ".json"] = ("pose_expression", own)
    files = {path: (kind, pretty(value).encode()) for path, (kind, value) in files.items()}

    manifest = json.loads((PACKAGE / "manifest.human.pack.json").read_text())
    others = [own for own in manifest["payloads"] if own["path"] not in files and own["kind"] != "pose_expression"]
    manifest["payloads"] = sorted(others + [
        {"path": path, "bytes": len(data), "digest": list(hashlib.sha256(data).digest()), "required": True, "kind": kind}
        for path, (kind, data) in files.items()
    ], key=lambda own: own["path"])
    assets = {key: own for key, own in manifest["assets"].items() if own["kind"] != "expression"}
    for own in expressions:
        path = "expressions/" + own["id"].rsplit("/", 1)[1] + ".json"
        assets[own["id"]] = {"kind": "expression", "payloads": [path], "dependencies": ["human.core/poses/hm08"]}
    manifest["assets"] = dict(sorted(assets.items()))
    manifest["content_digest"] = seal(manifest)
    files = {path: data for path, (_, data) in files.items()}
    files["manifest.human.pack.json"] = pretty(manifest).encode()
    return files


files = package()
old = [path for path, data in files.items() if not (PACKAGE / path).is_file() or (PACKAGE / path).read_bytes() != data]
if "--check" in sys.argv[1:]:
    print("the package is not up to date: " + ", ".join(old) if old else "the package is up to date")
    sys.exit(bool(old))
for path in old:
    (PACKAGE / path).write_bytes(files[path])
print(f"{len(units) + len(KEPT)} units and {len(EXPRESSIONS)} expressions, {len(old)} files changed")
