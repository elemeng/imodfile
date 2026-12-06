# imodfile

**Read, write, and inspect IMOD model files (`.mod`) from Python.**

[![PyPI](https://img.shields.io/pypi/v/imodfile.svg?logo=pypi&label=PyPI)](https://pypi.org/project/imodfile/)
[![CI](https://github.com/elemeng/imodfile/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/elemeng/imodfile/actions)
[![MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/elemeng/imodfile/blob/master/LICENSE)

`imodfile` reads and writes the `.mod` model files used by the
[IMOD](https://bio3d.colorado.edu/imod/) electron microscopy toolkit.
It supports both the binary and ASCII formats and exposes contours, meshes,
and 3-D point coordinates as NumPy arrays.

The package is a compiled extension with abi3 wheels — no compiler needed for
`pip install`.

## Install

```bash
pip install imodfile
```

Requires Python 3.9+ on Linux, macOS, or Windows. NumPy is installed
automatically.

## Quick start

```python
import imodfile
import numpy as np

model = imodfile.load("cells.mod")

print(model.name)  # "IMOD-NewModel"
print(model.image_size)  # (1024, 1024, 300)
print(model.pixel_size)  # 0.868
print(len(model))  # number of objects

for obj in model.objects:
    print(obj.name, obj.color)
    for cont in obj.contours:
        pts = cont.points  # (N, 3) float32 ndarray
        print(pts.shape, cont.surface, cont.time)
```

`imodfile.load()` auto-detects binary and ASCII files.

## Create, modify, and save

```python
import imodfile
import numpy as np

model = imodfile.Model()
model.name = "new model"
model.image_size = (1024, 1024, 300)
model.pixel_size = 0.868

obj = model.add_object()
obj.name = "mitochondria"
obj.color = (1.0, 0.0, 0.0)  # RGB, each in [0, 1]

cont = obj.add_contour()
cont.points = np.array(
    [[0, 0, 0], [1, 0, 0], [0, 1, 0]],
    dtype=np.float32,
)
cont.surface = 1
cont.time = 1

model.save("output.mod")  # binary
model.save("output.txt")  # ASCII
model.save_points("points.txt")  # x y z text dump
```

## API

### Module

| API | Description |
|-----|-------------|
| `imodfile.load(path)` → `Model` | Load a `.mod` or ASCII file (auto-detected) |
| `imodfile.Model()` | Create an empty model |
| `imodfile.__version__` | Installed package version |

### `Model`

| API | Description |
|-----|-------------|
| `name`, `image_size`, `pixel_size` | Model metadata (read/write) |
| `objects` → `list[Object]` | All objects |
| `add_object()` → `Object` | Create a new empty object |
| `remove_object(index)` | Remove an object |
| `points()` → `ndarray (N, 3)` | All contour points as float32 (concatenated copy) |
| `store` | General-purpose storage (read/write) |
| `save(path)` | Write binary, or ASCII if the path ends in `.txt`/`.ascii` |
| `save_points(path)` | Write all points as text |
| `len(model)` | Number of objects |

### `Object`

| API | Description |
|-----|-------------|
| `name`, `color`, `flags` | Object metadata (read/write) |
| `contours` → `list[Contour]` | All contours |
| `meshes` → `list[Mesh]` | All meshes |
| `add_contour()` → `Contour` | Create a new empty contour |
| `remove_contour(index)` | Remove a contour |
| `add_mesh()` → `Mesh` | Create a new empty mesh |
| `remove_mesh(index)` | Remove a mesh |
| `points()` → `ndarray (N, 3)` | All contour points in this object (concatenated copy) |
| `contour_points()` → `list[ndarray]` | One `(N, 3)` array per contour |
| `label`, `store` | Label list and general-purpose storage (read/write) |
| `len(obj)` | Number of contours |

### `Contour`

| API | Description |
|-----|-------------|
| `points` | `(N, 3)` float32 array (read/write) |
| `point(index)` → `(x, y, z)` | Coordinates of one point; negative indices count from the end |
| `set_point(index, (x, y, z))` | Move one point, leaving its size untouched |
| `add_point((x, y, z))` | Append a point |
| `insert_point(index, (x, y, z))` | Insert a point; `index` may equal the point count |
| `remove_point(index)` → `(x, y, z)` | Remove a point and return it |
| `clear_points()` | Drop every point |
| `sizes` | Per-point sizes, `list[float]` or `None` (read/write) |
| `psize` | Number of points (read-only) |
| `surface`, `time`, `flags` | Contour metadata (read/write) |
| `label`, `store` | Label list and general-purpose storage (read/write) |
| `len(cont)` | Number of points |

### `Mesh`

| API | Description |
|-----|-------------|
| `vertices` | `(N, 3)` float32 array (read/write) |
| `vertex(index)` → `(x, y, z)` | Coordinates of one vertex; negative indices count from the end |
| `set_vertex(index, (x, y, z))` | Move one vertex |
| `add_vertex((x, y, z))` | Append a vertex |
| `insert_vertex(index, (x, y, z))` | Insert a vertex, shifting the index entries after it |
| `remove_vertex(index)` → `(x, y, z)` | Remove a vertex, dropping its index entries and shifting the rest |
| `clear_vertices()` | Drop every vertex and the whole index list |
| `indices` | Index list with sentinels (`-1` end, `-22` polygon end, …) |
| `store` | General-purpose storage (read/write) |
| `len(mesh)` | Number of vertices |

### `Label`, `LabelItem`, `Store`, `StoreItem`

| API | Description |
|-----|-------------|
| `Label(name=None, items=None)` | Label list; `name` (read/write), `items` (read/write), `len()`, `add_item(name, index)`, `remove_item(index)` |
| `LabelItem(name, index)` | One label entry; `name` and `index` (read/write) |
| `Store(items=None)` | General storage; `items` (read/write), `len()`, `add_float(index, value)`, `add_int(index, value)`, `remove_item(index)`, `clear()` |
| `StoreItem(kind, flags, index, value)` | Float-valued record; `StoreItem.int(...)` builds an int-valued one |
| `StoreItem.value` / `.value_int` | The two views of the same four bytes; assigning either keeps the other in step |

Point arrays returned by getters are copies. Assign a new `(N, 3)` float32
array to update points; assigning `cont.points` keeps the per-point sizes when
the new array has the same length and drops them otherwise. `model.points()` and
`obj.points()` concatenate every contour without recording which contour a row
came from — use `obj.contour_points()` or `contour.points` when that matters.
Individual point edits (`add_point`, `insert_point`, `remove_point`, …) keep the
per-point sizes in step, giving inserted points the default size `-1.0`.

Object, contour, and mesh handles refer to a specific element: they keep working
when other elements are removed, and raise `IndexError` once the element they
refer to is gone. `label` and `store` getters return copies — assign the value
back to persist changes.

## Formats

| Format | Read | Write |
|--------|:----:|:-----:|
| Binary (big-endian) | ✓ | ✓ |
| ASCII text | ✓ | ✓ |
| Legacy V0.1 | ✓ | — |

All binary chunk types are supported: objects, contours, meshes, materials,
clip planes, labels, point sizes, views, slicer angles, reference transforms,
meshing parameters, and general-purpose storage.

The ASCII dialect carries model metadata, objects, contours, points (with
optional per-point sizes), and meshes. It cannot represent stored views, slicer
angles, labels, clipping planes, meshing parameters, general-purpose storage, or
the object `extra` block, so converting to ASCII and back drops those fields —
save as `.mod` to keep everything.

## Errors

- `FileNotFoundError` — the input path does not exist.
- `ValueError` — the file is not valid IMOD data.
- `IndexError` — a handle refers to an element that has been removed.
- `OSError` — another I/O error occurred.

## Type hints

The wheel bundles an `imodfile.pyi` stub with `py.typed`, so editors and type
checkers see the full API (NumPy array shapes included).

## Links

- Source code and issues: <https://github.com/elemeng/imodfile>
- Release notes: <https://github.com/elemeng/imodfile/releases>

## License

MIT — see [LICENSE](https://github.com/elemeng/imodfile/blob/master/LICENSE).
