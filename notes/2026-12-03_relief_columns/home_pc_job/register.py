"""The camera of TIR from the kernels' geometry, turned by the pointing fitted on Ryugu's silhouette: the one function
of the note's register.py (notes/2026-12-02_ryugu_tir) that the job uses; the fit itself ran on the Mac and its
results are inputs/registration.csv."""

import numpy as np
from scipy.spatial.transform import Rotation

import ryugu

IFOV = ryugu.PIXEL / ryugu.FOCAL


def camera(g, turn=(0.0, 0.0, 0.0)):
    """`(pos, dir, up)` for `radiance.thermal_image` from the kernels' geometry `g`, the camera turned by `turn`:
    `(right, down, twist)`, the first two in pixels (the scene moves that way in the image), the third in degrees
    about the boresight. TIR's +X is the image's right and its +Y the image's bottom."""
    dx, dy, twist = turn
    w = np.array([dy * IFOV, -dx * IFOV, np.radians(twist)])      # about X, about Y, about Z (camera axes)
    cam = Rotation.from_rotvec(w).as_matrix().T @ g["cam"]
    return g["sc"], cam[2], -cam[1]
