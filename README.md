<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://bio3d.colorado.edu/imod/taglines/imod-dark.svg">
  <img alt="imodfile" src="https://bio3d.colorado.edu/imod/taglines/imod-light.svg" height="80">
</picture>

# imodfile

**Pure-Rust decoder/encoder for IMOD model files** — read, write, and inspect
`.mod` files used by the [IMOD](https://bio3d.colorado.edu/imod/) electron
microscopy toolkit.

[![Crates.io][crates-badge]][crates-url]
[![Documentation][docs-badge]][docs-url]
[![MIT licensed][mit-badge]][mit-url]

[crates-badge]: https://img.shields.io/crates/v/imodfile.svg
[crates-url]: https://crates.io/crates/imodfile
[docs-badge]: https://img.shields.io/docsrs/imodfile
[docs-url]: https://docs.rs/imodfile
[mit-badge]: https://img.shields.io/badge/license-MIT-blue.svg
[mit-url]: https://github.com/elemeng/imodfile/blob/main/LICENSE

---

## Quick start

```rust,no_run
use imodfile::Imod;

// Load a model (auto-detects binary vs ASCII)
let model = Imod::load("cells.mod").unwrap();
println!("{} objects, {} views", model.obj.len(), model.view.len());

// Iterate over every point with context
for (oi, ci, pi, pt) in model.points() {
    println!("[obj {oi}][cont {ci}][pt {pi}]  {} {} {}", pt.x, pt.y, pt.z);
}

// Write points to a text file (one `x y z` per line)
model.save_points("points.txt").unwrap();

// Save back as binary or ASCII (chosen by extension)
model.save("output.mod").unwrap();
model.save("output.txt").unwrap();
```

## Key types

| Type | Description |
|------|-------------|
| [`Imod`] | Top-level model — image dimensions, transforms, views, objects |
| [`Iobj`] | A named object with colour, material, contours, and meshes |
| [`Icont`] | A contour — open or closed series of [`Ipoint`]s |
| [`Imesh`] | Triangle/quad mesh with vertex and index lists |
| [`Ipoint`] | Single 3-D coordinate `{ x, y, z }` |
| [`Iview`] | Camera/view configuration |

## Reading

| API | Description |
|-----|-------------|
| `Imod::load(path)` | Open by path, auto-detect binary vs ASCII |
| `read_binary(&mut reader)` | From any `Read + Seek` (binary format) |
| `read_ascii(&mut reader)` | From any `Read` (ASCII format) |

## Writing

| API | Description |
|-----|-------------|
| `model.save(path)` | Write to path; binary unless extension is `.txt`/`.ascii` |
| `model.save_points(path)` | Write contour points to a text file |
| `model.write_points(&mut writer)` | Stream points to any `Write` impl |
| `write_binary(&mut writer, &model)` | Write to any `Write + Seek` (binary) |
| `write_ascii(&mut writer, &model)` | Write to any `Write` (ASCII) |

## Accessing points

| API | Yields | Notes |
|-----|--------|-------|
| `model.points()` | `(obj, cont, pt, &Ipoint)` | Zero-allocation iterator over all points in the model |
| `obj.points()` | `(cont, pt, &Ipoint)` | Zero-allocation iterator over all points in one object |
| `model.to_points()` | `String` | Formatted text — one `x y z` per line, contours separated by blank lines |

## Format support

| Format | Read | Write |
|--------|:----:|:-----:|
| Binary (big-endian) | ✓ | ✓ |
| ASCII text | ✓ | ✓ |
| Legacy V0.1 | ✓ | — |

All chunk types are supported: objects, contours, meshes, materials, clip planes,
labels, point sizes, views, slicer angles, reference transforms, meshing
parameters, and general-purpose storage.

## CLI

The `imodfile` binary doubles as a command-line tool:

```text
imodfile <input.mod>                     # dump model info
imodfile <input.mod> <output.mod>        # copy / convert
imodfile <input.mod> output.txt          # convert to ASCII
imodfile <input.mod> output.txt --points # extract point coordinates
imodfile <input.mod> --points            # print points to stdout
```

## Modules

| Module | Contents |
|--------|----------|
| [`model`] | All data types — `Imod`, `Iobj`, `Icont`, `Imesh`, `Ipoint`, ... |
| [`binary`] | Low-level binary reader and writer |
| [`ascii`] | Low-level ASCII reader and writer |
| [`chunk_ids`] | 4-byte magic constants for the binary format |
| [`error`] | `ImodError` / `ImodResult` |
| [`store`] | General-purpose storage helpers |

## License

This project is licensed under the [MIT License](LICENSE).
