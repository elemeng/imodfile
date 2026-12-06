# imodfile

**Decode, encode, and inspect IMOD model files — from Rust and Python.**
Read and write `.mod` files used by the [IMOD](https://bio3d.colorado.edu/imod/)
electron microscopy toolkit, in both binary and ASCII formats.

<p>
  <a href="https://pypi.org/project/imodfile/"><img src="https://img.shields.io/pypi/v/imodfile.svg?logo=pypi&label=PyPI" alt="PyPI"></a>
  <a href="https://crates.io/crates/imodfile"><img src="https://img.shields.io/crates/v/imodfile.svg" alt="Crates.io"></a>
  <a href="https://docs.rs/imodfile"><img src="https://img.shields.io/docsrs/imodfile" alt="Documentation"></a>
  <a href="https://github.com/elemeng/imodfile/blob/master/LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT licensed"></a>
  <a href="https://github.com/elemeng/imodfile/actions"><img src="https://img.shields.io/github/actions/workflow/status/elemeng/imodfile/ci.yml?branch=master" alt="CI"></a>
</p>

---

## Install

### Rust crate

```bash
cargo add imodfile
```

Requires Rust 1.85 or newer (the crate uses the 2024 edition).

### Python package

```bash
pip install imodfile
```

Prebuilt abi3 wheels (Python 3.9+) are attached to every
[GitHub release](https://github.com/elemeng/imodfile/releases). Open the
release's **Assets** section, download the wheel for your platform, and
install it:

```bash
pip install imodfile-<version>-cp39-abi3-<platform>.whl
```

To build from source:

```bash
pip install maturin
maturin build --release --features python
pip install target/wheels/imodfile-*.whl
```

### CLI tool

```bash
cargo install imodfile
```

## Quick start (Rust)

```rust,no_run
use imodfile::Imod;

let model = Imod::load("cells.mod").unwrap();
println!("{} objects, {} views", model.obj.len(), model.view.len());

// Iterate over every point with indices
for (oi, ci, pi, pt) in model.points() {
    println!("[obj {oi}][cont {ci}][pt {pi}]  {} {} {}", pt.x, pt.y, pt.z);
}

// Dump all points as text
model.save_points("points.txt").unwrap();

// Save back as binary or ASCII (chosen by extension)
model.save("output.mod").unwrap();
model.save("output.txt").unwrap();
```

## Quick start (Python)

```python
import imodfile
import numpy as np

model = imodfile.load("cells.mod")
print(model.name, model.image_size)

for obj in model.objects:
    for cont in obj.contours:
        pts = cont.points  # (N, 3) float32 array
        xs, ys, zs = pts[:, 0], pts[:, 1], pts[:, 2]

# Create new objects and contours
obj = model.add_object()
obj.name = "mitochondria"
obj.color = (1.0, 0.0, 0.0)

cont = obj.add_contour()
cont.points = np.array([[0, 0, 0], [1, 0, 0], [0, 1, 0]], dtype=np.float32)

model.save("output.mod")
model.save("output.txt")  # ASCII format
model.save_points("points.txt")  # point dump
```

## Development

The Python side uses [uv](https://docs.astral.sh/uv/) (environment + lockfile),
[ruff](https://docs.astral.sh/ruff/) (lint + format), and
[ty](https://docs.astral.sh/ty/) (type checking).

```bash
# Create .venv, build the extension, and install the dev tools
uv sync

# Lint, format, and type-check
uv run ruff check .
uv run ruff format --check .
uv run ty check

# Python tests (against the extension in .venv)
uv run pytest tests/test_python.py -v
```

Rust tests and the full suite:

```bash
# Everything (Rust + Python)
bash tests/test.sh

# Rust only
cargo test
cargo test --test proptests

# Fuzz the parsers and the write/read round-trip (each runs indefinitely)
cargo fuzz run fuzz_binary
cargo fuzz run fuzz_ascii
cargo fuzz run fuzz_roundtrip
```

The test suite covers:

| Suite                 | Tests                                                                                                          |
| --------------------- | -------------------------------------------------------------------------------------------------------------- |
| Rust integration      | 20 tests — binary/ASCII round-trip, labels, point sizes, clip planes, views, edge cases, real-file round-trip, corrupt-input rejection |
| Property-based        | 3 tests — randomized models verify write→read fidelity, byte-stable re-encoding, and stale-count invariance      |
| Doc-tests             | 11 tests — API documentation examples that compile and run                                                     |
| Raw byte verification | Binary writer magic, tags, field layout, IEOF marker                                                           |
| Python bindings       | 22 tests — load, read, create, modify, save, error handling, round-trip, handle identity                      |
| Fuzz testing          | 3 `cargo-fuzz` targets — binary reader, ASCII reader, and write/read round-trip                 |

CI (GitHub Actions) runs the Rust tests, clippy, docs, ruff, ty, and pytest on every
push and pull request. Pushing a `v*` tag triggers the release workflow, which builds
the sdist and wheels for Linux/macOS/Windows, publishes them to PyPI, and attaches
them to the GitHub release. Add the version's notes under its heading in
`CHANGELOG.md` before tagging.

## Data model

```text
Imod  (top-level model)
 ├── name, flags, pixsize, units
 ├── obj: Vec<Iobj>
 │    ├── Iobj  (object)
 │    │   ├── name, color, flags, drawmode
 │    │   ├── cont: Vec<Icont>
 │    │   │   └── Icont  (contour)
 │    │   │       ├── pts: Vec<Ipoint>  ← 3-D coordinates
 │    │   │       ├── sizes, flags, time, surf
 │    │   │       └── label, store
 │    │   ├── mesh: Vec<Imesh>
 │    │   │   └── Imesh  (mesh)
 │    │   │       ├── vert: Vec<Ipoint>
 │    │   │       ├── list: Vec<i32>  (indices + sentinels)
 │    │   │       └── flag, time, surf
 │    │   ├── clips: IclipPlanes
 │    │   ├── label, mesh_param
 │    │   └── store: Istore
 │    └── ...
 ├── view: Vec<Iview>     (camera positions)
 ├── slicer_angles: Vec<SlicerAngles>
 ├── ref_image: Option<IrefImage>
 └── store: Istore

Ipoint { x: f32, y: f32, z: f32 }
```

## Key types

**Most users primarily work with `Imod` (model), `Iobj` (object), `Icont` (contour),
and `Ipoint` (3-D coordinate).** All types, flag constants, and reader/writer
functions are re-exported at the crate root for convenience, and also available
under their respective modules for qualified access.

| Type                      | Description                                                     |
| ------------------------- | --------------------------------------------------------------- |
| [`Imod`] / `Model`    | Top-level model — image dimensions, transforms, views, objects |
| [`Iobj`] / `Object`   | A named object with colour, material, contours, and meshes      |
| [`Icont`] / `Contour` | A contour — open or closed series of [`Ipoint`]s             |
| [`Imesh`] / `Mesh`    | Triangle/quad mesh with vertex and index lists                  |
| [`Ipoint`]              | Single 3-D coordinate `{ x, y, z }`                           |

For secondary types (`Iview`, `IclipPlanes`, `Ilabel`, `Istore`, `ImeshParams`,
`IrefImage`, `SlicerAngles`, flag constants, and the low-level
`read_binary` / `write_binary` / `read_ascii` / `write_ascii` functions),
import from `imodfile::model` or `imodfile::binary` / `imodfile::ascii` as needed.

## Rust API

| Use case        | API                                                                 |
| --------------- | ------------------------------------------------------------------- |
| Load a file     | `Imod::load(path)` — auto-detects binary vs ASCII                |
| Save a file     | `model.save(path)` — binary, or ASCII if path ends with `.txt`/`.ascii` |
| Iterate points  | `model.points()` → `(obj, cont, pt, &Ipoint)`                  |
| Format as text  | `model.to_points()` → `String`                                 |
| Write to writer | `model.write_points(&mut writer)`                                 |
| Low-level read  | `read_binary(&mut reader)` / `read_ascii(&mut reader)`          |
| Low-level write | `write_binary(&mut writer, &model)` / `write_ascii(...)`        |

Reading returns `ImodError::Io` for I/O failures, `ImodError::InvalidMagic` for
unrecognised data, and `ImodError::CorruptData` for truncated or malformed
files — malformed input never panics.

## Python API

| Python                                          | What it does                        |
| ----------------------------------------------- | ----------------------------------- |
| `imodfile.load(path)` → `Model`            | Load a file (auto-detect format)    |
| `imodfile.Model()`                            | Create an empty model               |
| `model.name`, `image_size`, `pixel_size`   | Model metadata (read/write)         |
| `model.save(path)`                            | Save (binary, or ASCII if `.txt`/`.ascii`) |
| `model.save_points(path)`                     | Write every point as `x y z` text   |
| `model.objects` → `list[Object]`           | All objects                         |
| `model.add_object()` / `remove_object(i)`  | Create / remove an object           |
| `model.points()` → `ndarray(N, 3)`         | Every point in the model (concatenated copy) |
| `model.store`                                 | General-purpose storage (read/write) |
| `obj.contours` → `list[Contour]`           | All contours in an object           |
| `obj.meshes` → `list[Mesh]`                 | All meshes in an object             |
| `obj.name`, `color`, `flags`             | Object metadata (read/write)        |
| `obj.add_contour()` / `remove_contour(i)`  | Create / remove a contour           |
| `obj.add_mesh()` / `remove_mesh(i)`        | Create / remove a mesh              |
| `obj.points()` → `ndarray(N, 3)`            | Every point in the object (concatenated copy) |
| `obj.contour_points()` → `list[ndarray]`    | One array per contour               |
| `obj.label`, `obj.store`                     | Label list and storage (read/write) |
| `cont.points` → `ndarray(N, 3)`            | Point coordinates (read/write)      |
| `cont.point(i)` / `cont.set_point(i, xyz)` | Read / move one point               |
| `cont.add_point(xyz)` / `insert_point(i, xyz)` | Append / insert a point          |
| `cont.remove_point(i)` / `clear_points()`   | Remove one point / all points       |
| `cont.sizes`                                  | Per-point sizes, `list[float]` or `None` (read/write) |
| `cont.surface`, `cont.time`, `cont.flags` | Contour metadata (read/write)       |
| `cont.label`, `cont.store`                   | Label list and storage (read/write) |
| `len(cont)`                                   | Number of points                    |
| `mesh.vertices` → `ndarray(N, 3)`          | Vertex coordinates (read/write)     |
| `mesh.vertex(i)` / `mesh.set_vertex(i, xyz)` | Read / move one vertex            |
| `mesh.add_vertex(xyz)` / `insert_vertex(i, xyz)` | Append / insert a vertex      |
| `mesh.remove_vertex(i)` / `clear_vertices()` | Remove one vertex / all vertices   |
| `mesh.indices` → `list[int]`                | Index list with sentinels (read/write) |
| `mesh.store`                                  | General-purpose storage (read/write) |
| `len(mesh)`                                   | Number of vertices                  |
| `Label`, `LabelItem`                          | Label lists and their entries       |
| `Store`, `StoreItem`                          | General-purpose storage records     |

Handles refer to a specific element: removing one object or contour leaves the
other handles valid, and a handle whose own element was removed raises
`IndexError`. Arrays handed out by getters are copies — assign a new `(N, 3)`
float32 array to update points. Assigning `cont.points` keeps the per-point
sizes when the new array has the same length and drops them otherwise; the
per-point edits (`add_point`, `insert_point`, `remove_point`, …) keep sizes in
step and give inserted points the default size `-1.0`. `model.points()` and
`obj.points()` concatenate every contour without recording which contour a row
came from, so use `obj.contour_points()` or `cont.points` when that matters.
Inserting or removing a mesh vertex shifts the index entries so they keep
addressing the same vertices. `label` and `store` getters return copies — assign
the value back to persist changes. Errors surface as `FileNotFoundError`,
`ValueError` (invalid model data), `IndexError` (stale handle or out-of-range
index), and `OSError`.

The `.pyi` stub is bundled in the wheel for IDE autocomplete.

## CLI

```text
imodfile <input.mod>                     # dump model info
imodfile <input.mod> <output.mod>        # copy / convert
imodfile <input.mod> output.txt          # convert to ASCII
imodfile <input.mod> output.txt --points # extract point coordinates
imodfile <input.mod> --ascii             # write ASCII to stdout
imodfile <input.mod> --ascii-in          # read the input as ASCII
imodfile <input.mod> --points            # print points to stdout
imodfile --help                          # usage
```

Usage errors (no input, unknown flag) exit with status 2; an unreadable or
invalid input exits with 1.

## Format support

| Format              | Read | Write |
| ------------------- | :--: | :---: |
| Binary (big-endian) |  ✓  |  ✓  |
| ASCII text          |  ✓  |  ✓  |
| Legacy V0.1         |  ✓  |  —  |

All binary chunk types are supported: objects, contours, meshes, materials, clip
planes, labels, point sizes, views, slicer angles, reference transforms, meshing
parameters, and general-purpose storage.

The ASCII dialect carries model metadata, objects, contours, points (with
optional per-point sizes), and meshes. It cannot represent stored views, slicer
angles, labels, clipping planes, meshing parameters, general-purpose storage, or
the object `extra` block, so converting to ASCII and back drops those fields —
save as `.mod` to keep everything.

The binary and ASCII parsers are fuzz-tested via `cargo-fuzz` for crash-resistant
handling of arbitrary or corrupted input, and the writers are covered by a
write→read round-trip target. Property-based tests with `proptest` verify
write→read round-trip correctness across randomly generated models.

## Read/write flow

```text
                ┌──────────────────┐
                │  imodfile crate  │
                └─────────┬────────┘
                          │
            ┌─────────────┴─────────────┐
            ▼                           ▼
    ┌───────────────┐           ┌───────────────┐
    │  Imod::load() │           │  Imod::save() │
    │    / read()   │           │    / write()  │
    └───────┬───────┘           └───────┬───────┘
            │                           │
    ┌───────┴───────┐           ┌───────┴───────┐
    │  detect       │           │  path ends    │
    │  format       │           │  with .txt?   │
    └───────┬───────┘           └───────┬───────┘
            │                           │
    ┌───────┴───────┐           ┌───────┴───────┐
    ▼               ▼           ▼               ▼
 ┌──────┐    ┌──────────┐  ┌──────────┐      ┌──────┐
 │binary│    │  ASCII   │  │  ASCII   │      │binary│
 │reader│    │  reader  │  │  writer  │      │writer│
 └──────┘    └──────────┘  └──────────┘      └──────┘
      │            │             │               │
      ▼            ▼             ▼               ▼
  .mod file   .txt file      .txt file       .mod file
   (binary)    (ASCII)       (ASCII)          (binary)
```

## Modules

| Crate module    | Contents                                                                |
| --------------- | ----------------------------------------------------------------------- |
| [`model`]     | Data types — `Imod`, `Iobj`, `Icont`, `Imesh`, `Ipoint`, ... |
| [`binary`]    | Binary format reader and writer                                         |
| [`ascii`]     | ASCII format reader and writer                                          |
| [`chunk_ids`] | 4-byte magic constants                                                  |
| [`error`]     | `ImodError` / `ImodResult`                                          |
| [`store`]     | General-purpose storage helpers                                         |

## License

MIT — see [LICENSE](https://github.com/elemeng/imodfile/blob/master/LICENSE) for the full text.
