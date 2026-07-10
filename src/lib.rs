#![doc = include_str!("../README.md")]
//!
//! Read, write, and inspect [IMOD](https://bio3d.colorado.edu/imod/) model files
//! (`.mod`) from Rust.  Supports both the **binary** and **ASCII** formats used
//! by the IMOD/3dmod ecosystem for 3-D electron microscopy contour data.
//!
//! ## Quick start
//!
//! ```no_run
//! use imodfile::Imod;
//!
//! // Load a model by path (auto-detects binary vs ASCII)
//! let model = Imod::load("model.mod").unwrap();
//!
//! // Iterate over every point with context
//! for (obj, cont, pt, point) in model.points() {
//!     println!("obj {obj} cont {cont} pt {pt}: {} {} {}", point.x, point.y, point.z);
//! }
//!
//! // Save back to file (binary or ASCII, detected from extension)
//! model.save("output.mod").unwrap();
//! ```
//!
//! ## Key types
//!
//! | Type | Role |
//! |------|------|
//! | [`Imod`] | Top-level model (image size, transforms, views, objects) |
//! | [`Iobj`] | A named object with colour, material, contours, meshes |
//! | [`Icont`] | A contour: series of [`Ipoint`]s, open or closed |
//! | [`Imesh`] | Triangle/quad mesh with vertex and index lists |
//! | [`Ipoint`] | 3-D coordinate `{x, y, z}` |
//! | [`Iview`] | Camera/view configuration |
//! | [`IclipPlanes`] | Clipping planes for an object or view |
//! | [`Ilabel`] | Named labels for contours or surfaces |
//!
//! ## Reading
//!
//! | API | Returns | Use case |
//! |-----|---------|----------|
//! | [`Imod::load`] | `ImodResult<Imod>` | Open by path, auto-detect format |
//! | [`read_binary`] | `ImodResult<Imod>` | From any `Read + Seek` (binary) |
//! | [`read_ascii`] | `ImodResult<Imod>` | From any `Read` (ASCII) |
//! | `imodfile::read` | `ImodResult<Imod>` | Top-level alias for `Imod::load` |
//!
//! ## Writing
//!
//! | API | Input | Use case |
//! |-----|-------|----------|
//! | [`Imod::save`] | `&str` path | Write to path, auto-choose format from extension |
//! | [`Imod::save_points`] | `&str` path | Write contour points to text file |
//! | [`Imod::write_points`] | `&mut dyn Write` | Stream points to any writer |
//! | [`write_binary`] | `&mut (Write+Seek)` | To any writer (binary) |
//! | [`write_ascii`] | `&mut Write` | To any writer (ASCII) |
//! | `imodfile::write` | `&str` path + `&Imod` | Top-level alias for `Imod::save` |
//!
//! ## Point access
//!
//! | API | Yields | Notes |
//! |-----|--------|-------|
//! | [`Imod::points`] | `(obj, cont, pt, &Ipoint)` | Zero-allocation iterator over all points in the model |
//! | [`Iobj::points`] | `(cont, pt, &Ipoint)` | Zero-allocation iterator over all points in one object |
//! | [`Imod::to_points`] | `String` | Formatted string: one `x y z` per line, empty row between contours |
//!
//! ```no_run
//! use imodfile::Imod;
//!
//! let model = Imod::load("model.mod").unwrap();
//!
//! // Iterate with indices
//! for (oi, ci, pi, pt) in model.points() {
//!     // ...
//! }
//!
//! // Or dump everything as text
//! println!("{}", model.to_points());
//! model.save_points("points.txt").unwrap();
//! ```
//!
//! ## Format support
//!
//! | Format | Read | Write |
//! |--------|------|-------|
//! | Binary (big-endian) | ✓ | ✓ |
//! | ASCII text | ✓ | ✓ |
//! | Legacy V0.1 | ✓ | — |
//!
//! All chunk types are supported: objects, contours, meshes, materials,
//! clip planes, labels, point sizes, views, slicer angles, reference
//! transforms, meshing parameters, and general storage.
//!
//! ## Crate layout
//!
//! | Module | Contents |
//! |--------|----------|
//! | [`model`] | All data types ([`Imod`], [`Iobj`], [`Icont`], ...) |
//! | [`binary`] | Low-level binary reader/writer |
//! | [`ascii`] | Low-level ASCII reader/writer |
//! | [`chunk_ids`] | 4-byte magic constants |
//! | [`error`] | [`ImodError`] / [`ImodResult`] |
//! | [`store`] | General-purpose storage helpers |

pub mod ascii;
pub mod binary;
pub mod chunk_ids;
pub mod error;
pub mod model;
pub mod store;

pub use ascii::{read_ascii, write_ascii};
pub use binary::{read_binary, write_binary};
pub use error::{ImodError, ImodResult};
pub use model::{
    IclipPlanes, Icont, Iindex, Imesh, ImeshParams, Imod, Iobj,
    IobjPointsIter, ImodPointsIter,
    Iplane, Ipoint, IrefImage, Istore, IstoreItem, Iview, Ilabel,
    IlabelItem, SlicerAngles,
    // Flag constants
    IMODF_FLIPYZ, IMODF_HAS_MESH_THICK, IMODF_MAT1_IS_BYTES,
    IMODF_MULTIPLE_CLIP, IMODF_NEW_TO_3DMOD, IMODF_OTRANS_ORIGIN,
    IMODF_ROT90X, IMODF_TILTOK, IMODF_Z_FROM_MINUSPT5,
    IMOD_OBJFLAG_ANTI_ALIAS, IMOD_OBJFLAG_DRAW_LABEL,
    IMOD_OBJFLAG_FCOLOR, IMOD_OBJFLAG_FCOLOR_PNT,
    IMOD_OBJFLAG_FILL, IMOD_OBJFLAG_MCOLOR, IMOD_OBJFLAG_MESH,
    IMOD_OBJFLAG_NOLINE, IMOD_OBJFLAG_OFF, IMOD_OBJFLAG_OPEN,
    IMOD_OBJFLAG_OUT, IMOD_OBJFLAG_PNT_ON_SEC, IMOD_OBJFLAG_SCAT,
    IMOD_OBJFLAG_SCALE_WDTH, IMOD_OBJFLAG_TIME, IMOD_OBJFLAG_TWO_SIDE,
    IMOD_OBJFLAG_USE_VALUE,
};

/// Read an IMOD model from a file path, auto-detecting binary vs ASCII.
///
/// This is a thin wrapper around [`Imod::load`].
///
/// ```no_run
/// let model = imodfile::read("model.mod").unwrap();
/// ```
pub fn read(path: &str) -> ImodResult<Imod> {
    Imod::load(path)
}

/// Write an IMOD model to a file path.  Uses binary format unless the path
/// ends with `.txt` or `.ascii` (then ASCII).
///
/// This is a thin wrapper around [`Imod::save`].
///
/// ```no_run
/// let model = imodfile::read("model.mod").unwrap();
/// imodfile::write("output.mod", &model).unwrap();
/// ```
pub fn write(path: &str, model: &Imod) -> ImodResult<()> {
    model.save(path)
}
