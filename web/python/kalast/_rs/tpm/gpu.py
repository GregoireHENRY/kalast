"""`kalast._rs.tpm.gpu` in the page: not here yet (the thermal model's GPU parts)."""

from kalast._rs._page import missing


def __getattr__(name):
    return missing(f"kalast.tpm.gpu.{name}")
