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

# Fuzz the binary parser (runs indefinitely)
cargo fuzz run fuzz_binary
```

The test suite covers:

| Suite                 | Tests                                                                                                          |
| --------------------- | -------------------------------------------------------------------------------------------------------------- |
| Rust integration      | 20 tests — binary/ASCII round-trip, labels, point sizes, clip planes, views, edge cases, real-file round-trip, corrupt-input rejection |
| Property-based        | 3 tests — randomized models verify write→read fidelity, byte-stable re-encoding, and stale-count invariance      |
| Doc-tests             | 11 tests — API documentation examples that compile and run                                                     |
| Raw byte verification | Binary writer magic, tags, field layout, IEOF marker                                                           |
| Python bindings       | 22 tests — load, read, create, modify, save, error handling, round-trip, handle identity                      |
| Fuzz testing          | `cargo-fuzz` target for the binary parser (crash-resistant input handling)                                   |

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

## Python API

| Python                                          | What it does                        |
| ----------------------------------------------- | ----------------------------------- |
| `imodfile.load(path)` → `Model`            | Load a file (auto-detect format)    |
| `model.save(path)`                            | Save (binary, or ASCII if `.txt`) |
| `model.objects` → `list[Object]`           | All objects                         |
| `obj.contours` → `list[Contour]`           | All contours in an object           |
| `cont.points` → `ndarray(N, 3)`            | Point coordinates (read/write)      |
| `cont.surface`, `cont.time`, `cont.flags` | Contour metadata (read/write)       |
| `obj.add_contour()` → `Contour`            | Create a new contour                |
| `model.add_object()` → `Object`            | Create a new object                 |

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

## Format support

| Format              | Read | Write |
| ------------------- | :--: | :---: |
| Binary (big-endian) |  ✓  |  ✓  |
| ASCII text          |  ✓  |  ✓  |
| Legacy V0.1         |  ✓  |  —  |

All chunk types are supported: objects, contours, meshes, materials, clip planes,
labels, point sizes, views, slicer angles, reference transforms, meshing
parameters, and general-purpose storage.

The binary parser is fuzz-tested via `cargo-fuzz` for crash-resistant handling of
arbitrary or corrupted input. Property-based tests with `proptest` verify write→read
round-trip correctness across randomly generated models.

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
