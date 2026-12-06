# Changelog

## Unreleased

### Added

Python bindings now offer create, read, update, and delete at every level:

- `Object.remove_mesh(index)` completes mesh CRUD, and `add_mesh` /
  `remove_mesh` keep the header's real-mesh count in step, ignoring thickness
  meshes.
- Contour points can be edited individually: `point(i)`, `set_point(i, xyz)`,
  `add_point(xyz)`, `insert_point(i, xyz)`, `remove_point(i)`,
  `clear_points()`, and `len(contour)`. Negative indices count from the end.
- `Contour.sizes` exposes the per-point sizes. Individual point edits keep the
  list in step — inserted points get the default size `-1.0` — and assigning a
  list of the wrong length raises `ValueError`.
- Mesh vertices can be edited individually: `vertex(i)`, `set_vertex(i, xyz)`,
  `add_vertex(xyz)`, `insert_vertex(i, xyz)`, `remove_vertex(i)`,
  `clear_vertices()`, and `len(mesh)`. Inserting or removing a vertex shifts
  the index entries so they keep addressing the same vertices.
- `Object.contour_points()` returns one array per contour, so a point's contour
  is no longer lost in the concatenated `points()` arrays.
- `label` and `store` are exposed on every level that carries them — model,
  objects, contours, and meshes — through the new `Label`, `LabelItem`,
  `Store`, and `StoreItem` classes.

### Changed

- Assigning `contour.points` keeps the per-point sizes when the new array has
  the same length; it still drops them when the length changes.
- `Model.points()` and `Object.points()` document that they return a
  concatenated copy with no contour provenance.

## 0.3.0 — 2026-12-06

### Fixed

Binary format conformance with the IMOD specification:

- The reference-image chunk is read and written as `MINX` (not `IMNX`) with the
  documented 72-byte, six-point payload in `oscale, otrans, orot, cscale,
  ctrans, crot` order.
- General-storage chunks (`MOST`/`OBST`/`COST`/`MEST`) are a bare sequence of
  12-byte records; the previous count prefix and record layout were wrong.
- `CLIP`/`MCLP` headers are four single bytes and the plane count comes from the
  chunk size, not from the stored `count`.
- Slicer-angle records use a 32-byte label (`SLAN` is 60 bytes) and mesh skip
  lists (`SKLI`) hold floats.
- `VIEW` chunks are accounted for byte-exactly; a 4-byte chunk is read as the
  current-view index only. The writer now emits the `MINX`, current-view, and
  object-view payloads instead of dropping them.

Reader and writer robustness:

- Truncated files, negative counts, chunk-before-container (`CONT` without an
  object, …) and out-of-range object/contour/mesh indices now return
  `CorruptData` instead of panicking or reading out of bounds.
- File-declared sizes can no longer drive an unbounded allocation.
- Counts written to a file are derived from the vectors, so stale `*size`
  fields no longer produce files that cannot be read back.
- The writer no longer panics on empty clip-plane vectors or a negative
  `objvsize`, and no longer writes an empty per-point size chunk.
- The ASCII parser rejects negative or out-of-order indices, files that end
  mid-block, and invalid numbers instead of panicking or fabricating geometry;
  `resolution`/`threshold` no longer clobber the black/white levels and
  `b&w_level` keeps negative values.

Python bindings:

- Object, contour, and mesh handles identify their element, so removing one
  element no longer silently retargets a handle onto another.
- Assigning `contour.points` clears per-point sizes that no longer match.
- I/O errors use PyO3's `From<io::Error>` mapping and locks are poison-tolerant.

CLI:

- The model summary prints the contour index (not its point count), non-UTF-8
  arguments are treated as paths, `--points` flushes before exiting, `--ascii`
  writes to stdout, and usage errors (no arguments, unknown flags) exit with
  status 2.

Other:

- `Imod::load` falls back to ASCII for files shorter than four bytes and
  `save` matches `.txt`/`.ascii` case-insensitively.
- `Istore` helpers `add_float` and `add_int` no longer share the same value
  flags.
- `ImodError` is `#[non_exhaustive]`.

No panics outside tests:

- Library, binding, and CLI code contain no `unwrap`, `expect`, or `panic!`.
  Clippy now denies `unwrap_used`, `expect_used`, `panic`, `todo`,
  `unimplemented`, and `unreachable`; tests are exempted through `clippy.toml`.
- Python handles raise `IndexError` when their element is missing instead of
  aborting the interpreter, and a rejected insert or removal no longer leaves
  the model and its handle ids out of step.
- The ASCII reader collects per-point sizes as points are read, so a
  file-declared point count can no longer drive a large allocation.
- The binary writer rejects `VIEW` chunk sizes and label lengths that do not
  fit their stored fields instead of overflowing or truncating them.
- The CLI reports stdout/stderr write failures — a closed pipe, for example —
  and exits with status 1 instead of panicking.

### Changed

- Upgraded PyO3 to 0.30 and rust-numpy to 0.30.

### Removed

- Python 3.8 support. PyO3 0.30 and rust-numpy 0.30 both require Python 3.9
  or newer, so wheels are now built against `abi3-py39` (`cp39-abi3`) and
  `requires-python` is `>=3.9`.

### Packages

- abi3 wheels (Python 3.9+) for Linux x86_64/aarch64 (manylinux), macOS
  x86_64/arm64, and Windows x64.
- Source distribution.

## 0.2.4 — 2026-12-02

PyPI documentation release. No code changes.

### Changed

- The PyPI project page now uses a Python-only README (`README_PYPI.md`)
  instead of the combined Rust + Python GitHub README.
- The PyPI summary and documentation link now target Python users.

### Packages

- abi3 wheels (Python 3.8+) for Linux x86_64/aarch64 (manylinux), macOS
  x86_64/arm64, and Windows x64.
- Source distribution.

## 0.2.3 — 2026-12-02

First PyPI release.

### Added

- Binary and ASCII IMOD model reading and writing.
- Python API: load and save models, iterate objects and contours, read and
  write `(N, 3)` NumPy point arrays, and create objects, contours, and meshes.
- Bundled `imodfile.pyi` type stub with `py.typed`, plus `imodfile.__version__`.
- Python-native errors: `FileNotFoundError`, `ValueError`, `OSError`, and
  `IndexError` for invalidated positional handles.

### Packaging

- abi3 wheels for Linux, macOS, and Windows; sdist for other platforms.
- PyPI publishing via GitHub Actions trusted publishing.
- uv-based development environment with ruff and ty checks.
