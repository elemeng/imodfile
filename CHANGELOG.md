# Changelog

## 0.3.0 — 2026-12-06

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
