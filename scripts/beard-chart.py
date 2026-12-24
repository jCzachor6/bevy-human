#!/usr/bin/env python3
"""Unrolls the lower face of the reference head of hm08 into the chart of the beards.

    cargo run -p human_assets --example reference_mesh -- assets/packs/human.core/hm08-v1 mesh.json
    python3 scripts/beard-chart.py mesh.json

It needs NumPy. It writes crates/human_core/src/profile/hm08/beard.bin: for each vertex its number
(u16) and its place on the chart (two i16 in 1/16384 head widths), little endian. The chart keeps
the vertices that the table has now, so the borders of the skin around the eyes, the ears, the nose
and the red of the lips stay. To move a border, change the vertices of the table first.

The method is "as rigid as possible": each triangle keeps its shape and turns freely, and the places
of the vertices follow from all triangles together. The origin lies between the corners of the mouth, x
runs to the left of the human and y down over the chin.
"""
import json
import struct
import sys
from pathlib import Path

import numpy as np

TABLE = Path(__file__).parent.parent / "crates/human_core/src/profile/hm08/beard.bin"
SCALE = 16384
# The tops of the ears, whose distance is the width of the head, the red edge of the lips, and the
# lowest point of the chin.
EARS, LIPS, CHIN = (979, 7675), (455, 492), 5296
# The place of the red edge: the origin lies between the corners of the mouth, a little lower.
RED = -0.0303


def main():
    mesh = json.loads(Path(sys.argv[1]).read_text())
    points = np.array(mesh["positions"])
    known = [vertex for vertex, _, _ in struct.iter_unpack("<Hhh", TABLE.read_bytes())]
    local = {vertex: i for i, vertex in enumerate(known)}
    faces = []
    for polygon in mesh["polygons"]:
        if all(vertex in local for vertex in polygon):
            corners = [local[vertex] for vertex in polygon]
            faces += [(corners[0], corners[i], corners[i + 1]) for i in range(1, len(corners) - 1)]
    faces, skin = np.array(faces), points[known]
    width = np.linalg.norm(points[EARS[0]] - points[EARS[1]])

    places = unroll(skin, faces) / width
    # Both sides of the face are the mirror image of each other.
    twin = np.linalg.norm(skin[:, None] - (skin * [-1, 1, 1])[None], axis=2).argmin(0)
    places -= places[local[CHIN]]
    side = skin[:, 0].argmax()
    turn = places[side] - places[twin[side]]
    turn /= np.linalg.norm(turn)
    places = places @ np.array([[turn[0], -turn[1]], [turn[1], turn[0]]])
    places = np.stack([places[:, 0] - places[twin, 0], places[:, 1] + places[twin, 1]], 1) / 2
    lips = places[[local[vertex] for vertex in LIPS], 1].mean()
    places[:, 1] = (places[:, 1] - lips) * np.sign(places[local[CHIN], 1] - lips) + RED
    if places[side, 0] < 0:
        places[:, 0] *= -1

    report(skin / width, places, faces)
    rows = (np.round(places * SCALE)).astype(int)
    TABLE.write_bytes(b"".join(struct.pack("<Hhh", v, *row) for v, row in zip(known, rows)))


def unroll(skin, faces, steps=400):
    """The flat places of the vertices of a triangle mesh, in the unit of the mesh."""
    count = len(skin)
    edges = []
    for i in range(3):
        a, b, c = faces[:, i], faces[:, (i + 1) % 3], faces[:, (i + 2) % 3]
        p, q = skin[a] - skin[c], skin[b] - skin[c]
        cot = (p * q).sum(1) / np.linalg.norm(np.cross(p, q), axis=1)
        edges.append((a, b, 0.5 * np.maximum(cot, 0.02)))
    laplace = np.zeros((count, count))
    for a, b, w in edges:
        np.add.at(laplace, (a, b), -w)
        np.add.at(laplace, (b, a), -w)
    np.fill_diagonal(laplace, -laplace.sum(1))
    # One vertex stays, so that the rest is unique.
    inverse = np.linalg.inv(laplace[1:, 1:])
    # Each triangle in a plane of its own.
    along, other = (skin[faces[:, i]] - skin[faces[:, 0]] for i in (1, 2))
    normal = np.cross(along, other)
    u = along / np.linalg.norm(along, axis=1, keepdims=True)
    v = np.cross(normal / np.linalg.norm(normal, axis=1, keepdims=True), u)
    flat = np.zeros((len(faces), 3, 2))
    flat[:, 1, 0], flat[:, 2, 0], flat[:, 2, 1] = (along * u).sum(1), (other * u).sum(1), (other * v).sum(1)
    # Begin with the directions from a point behind the mouth.
    way = skin - [0, 0.71, 0.05]
    tilt = np.radians(-35)
    ahead, right = np.array([0, np.sin(tilt), np.cos(tilt)]), np.array([1.0, 0, 0])
    x, y = way @ right, way @ np.cross(ahead, right)
    far = np.maximum(np.hypot(x, y), 1e-9)
    places = np.stack([x, y], 1) / far[:, None] * np.arctan2(far, way @ ahead)[:, None] * 0.09
    for _ in range(steps):
        covariance = np.zeros((len(faces), 2, 2))
        for i, (a, b, w) in enumerate(edges):
            edge = flat[:, (i + 1) % 3] - flat[:, i]
            covariance += w[:, None, None] * np.einsum("ni,nj->nij", places[b] - places[a], edge)
        left, _, right_ = np.linalg.svd(covariance)
        left[:, :, 1] *= np.where(np.linalg.det(left @ right_) < 0, -1, 1)[:, None]
        turns = left @ right_
        goal = np.zeros((count, 2))
        for i, (a, b, w) in enumerate(edges):
            edge = np.einsum("nij,nj->ni", turns, flat[:, (i + 1) % 3] - flat[:, i]) * w[:, None]
            np.add.at(goal, b, edge)
            np.add.at(goal, a, -edge)
        places = np.concatenate([np.zeros((1, 2)), inverse @ goal[1:]])
    return places


def report(skin, places, faces):
    """How much the chart stretches the skin, and whether it folds."""
    p, q = (np.stack([v[faces[:, i]] - v[faces[:, 0]] for i in (1, 2)], 2) for v in (skin, places))
    u = p[:, :, 0] / np.linalg.norm(p[:, :, 0], axis=1, keepdims=True)
    w = p[:, :, 1] - (p[:, :, 1] * u).sum(1, keepdims=True) * u
    w /= np.linalg.norm(w, axis=1, keepdims=True)
    own = np.stack([np.einsum("ni,nij->nj", u, p), np.einsum("ni,nij->nj", w, p)], 1)
    change = q @ np.linalg.inv(own)
    sizes, sides = np.linalg.svd(change, compute_uv=False), np.sign(np.linalg.det(change))
    print(f"{len(places)} vertices, {len(faces)} triangles, {int((sides != sides[0]).sum())} folds")
    for name, size in zip(("longest", "shortest"), sizes.T):
        print(f"{name} change of a length, 1 %, half and 99 %: {np.percentile(size, [1, 50, 99]).round(2)}")


if __name__ == "__main__":
    main()
