"""`kalast._rs.tpm.column` in the page: a column's depths, temperatures and
diffusivities, three arrays the script changes in place. The page's Python
holds them; the engine's words for it are `repr`'s."""

import numpy

from kalast._rs._page import Properties, _fn, _strict


class Column:
    def __init__(self, z, prop, t_init):
        z = _strict(z, numpy.float32, 1, "z")
        if not isinstance(prop, Properties):
            raise TypeError(f"argument 'prop': '{type(prop).__name__}' object cannot be converted to 'Properties'")
        self._z = numpy.array(z, dtype=numpy.float32)
        self._t = numpy.full_like(self._z, numpy.float32(t_init))
        self._d = numpy.full_like(self._z, numpy.float32(prop.diffusivity))

    @property
    def z(self):
        return self._z

    @property
    def t(self):
        return self._t

    @property
    def d(self):
        return self._d

    def clone(self):
        other = object.__new__(Column)
        other._z, other._t, other._d = self._z.copy(), self._t.copy(), self._d.copy()
        return other

    def __repr__(self) -> str:
        return _fn("column_repr", self._z, self._t, self._d)
