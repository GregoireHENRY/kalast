"""A coarser Ryugu, for what the whole shape cannot afford: the exchange between facets and the craters'
columns. The 200k shape's vertices are gathered by cells of a grid (each cell's vertices become their mean),
and the facets that collapse are dropped.

    .venv/bin/python coarse.py [cell in m]
"""

import sys

import numpy as np

import ryugu


def gather(v, idx, cell):
    """`(vertices, indices)` of the shape with its vertices gathered by cells `cell` m wide."""
    key = np.floor(v / cell).astype(np.int64)
    _, inverse, counts = np.unique(key, axis=0, return_inverse=True, return_counts=True)
    inverse = inverse.ravel()
    nv = np.zeros((len(counts), 3))
    np.add.at(nv, inverse, v)
    nv /= counts[:, None]
    f = inverse[idx]
    f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 0] != f[:, 2])]
    # A facet once, whichever corner it starts from.
    r = np.argmin(f, axis=1)
    f = np.stack([f[np.arange(len(f)), r], f[np.arange(len(f)), (r + 1) % 3], f[np.arange(len(f)), (r + 2) % 3]], axis=1)
    f = np.unique(f, axis=0)
    return nv, f.astype(np.uint32)


def measures(v, idx):
    a, b, c = v[idx[:, 0]], v[idx[:, 1]], v[idx[:, 2]]
    n = np.cross(b - a, c - a)
    area = 0.5 * np.linalg.norm(n, axis=1)
    volume = np.einsum("ij,ij->i", a, np.cross(b, c)).sum() / 6.0
    outward = (np.einsum("ij,ij->i", n, (a + b + c) / 3.0) > 0).mean()
    return dict(vertices=len(v), facets=len(idx), area_km2=area.sum() / 1e6, volume_km3=volume / 1e9, edge_m=float(np.sqrt(np.median(area) * 4 / np.sqrt(3))), outward=float(outward))


def shape(cell=24.0):
    v, idx = ryugu.shape()
    return gather(v, idx, cell)


if __name__ == "__main__":
    cell = float(sys.argv[1]) if len(sys.argv) > 1 else 24.0
    v, idx = ryugu.shape()
    print("whole:", measures(v, idx))
    cv, cidx = gather(v, idx, cell)
    print(f"cells of {cell} m:", measures(cv, cidx))
    # Every edge shared by two facets, as a closed surface has it?
    e = np.sort(np.concatenate([cidx[:, [0, 1]], cidx[:, [1, 2]], cidx[:, [2, 0]]]), axis=1)
    _, n = np.unique(e, axis=0, return_counts=True)
    print("edges shared by 2 facets:", float((n == 2).mean()), " by 1:", int((n == 1).sum()), " by more:", int((n > 2).sum()))
