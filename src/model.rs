//! Data model types mirroring the IMOD C structures.

use std::io::{Read, Seek, Write};

use crate::chunk_ids::*;

// ── Point iterator types ──

/// Iterator over all points in a model, yielding `(object, contour, point, &Ipoint)`.
#[derive(Debug, Clone)]
pub struct ImodPointsIter<'a> {
    obj_idx: usize,
    cont_idx: usize,
    pt_idx: usize,
    model: &'a Imod,
}

impl<'a> Iterator for ImodPointsIter<'a> {
    type Item = (usize, usize, usize, &'a Ipoint);

    fn next(&mut self) -> Option<Self::Item> {
        while self.obj_idx < self.model.obj.len() {
            let obj = &self.model.obj[self.obj_idx];
            while self.cont_idx < obj.cont.len() {
                let cont = &obj.cont[self.cont_idx];
                if self.pt_idx < cont.pts.len() {
                    let item = (
                        self.obj_idx,
                        self.cont_idx,
                        self.pt_idx,
                        &cont.pts[self.pt_idx],
                    );
                    self.pt_idx += 1;
                    return Some(item);
                }
                self.pt_idx = 0;
                self.cont_idx += 1;
            }
            self.cont_idx = 0;
            self.obj_idx += 1;
        }
        None
    }
}

/// Iterator over all points in an object, yielding `(contour, point, &Ipoint)`.
#[derive(Debug, Clone)]
pub struct IobjPointsIter<'a> {
    cont_idx: usize,
    pt_idx: usize,
    obj: &'a Iobj,
}

impl<'a> Iterator for IobjPointsIter<'a> {
    type Item = (usize, usize, &'a Ipoint);

    fn next(&mut self) -> Option<Self::Item> {
        while self.cont_idx < self.obj.cont.len() {
            let cont = &self.obj.cont[self.cont_idx];
            if self.pt_idx < cont.pts.len() {
                let item = (self.cont_idx, self.pt_idx, &cont.pts[self.pt_idx]);
                self.pt_idx += 1;
                return Some(item);
            }
            self.pt_idx = 0;
            self.cont_idx += 1;
        }
        None
    }
}

// ── Primitive types ──

/// A 3D point with single-precision coordinates.
///
/// Stored as three `f32` values representing
/// the X, Y, and Z position in the model's coordinate space.
/// Coordinates are typically in pixels relative to the image volume origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ipoint {
    /// X coordinate (column / width axis).
    pub x: f32,
    /// Y coordinate (row / height axis).
    pub y: f32,
    /// Z coordinate (slice / depth axis).
    pub z: f32,
}

impl Default for Ipoint {
    fn default() -> Self {
        Ipoint {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }
    }
}

/// Current-index triple tracking the selected object, contour, and point.
///
/// Used by IMOD's GUI to remember the cursor position.  All fields default to `-1`
/// (nothing selected).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Iindex {
    /// Currently selected object index, or `-1` if none.
    pub object: i32,
    /// Currently selected contour index within that object, or `-1`.
    pub contour: i32,
    /// Currently selected point index within that contour, or `-1`.
    pub point: i32,
}

impl Default for Iindex {
    fn default() -> Self {
        Iindex {
            object: -1,
            contour: -1,
            point: -1,
        }
    }
}

/// A single clipping plane defined by the equation `Ax + By + Cz + D = 0`.
///
/// Points on the side of the plane toward which the normal points are kept;
/// points on the other side are clipped (hidden).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Iplane {
    /// Coefficient A of the plane equation.
    pub a: f32,
    /// Coefficient B of the plane equation.
    pub b: f32,
    /// Coefficient C of the plane equation.
    pub c: f32,
    /// Coefficient D of the plane equation (offset from origin).
    pub d: f32,
}

impl Default for Iplane {
    fn default() -> Self {
        Iplane {
            a: 0.0,
            b: 0.0,
            c: -1.0,
            d: 0.0,
        }
    }
}

/// A set of clipping planes (up to [`IMOD_CLIPSIZE`]).
///
/// Each active plane has a corresponding `normal` (direction) and `point`
/// (a point on the plane).  The plane is defined as
/// `dot(normal, (P - point)) >= 0` for kept geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct IclipPlanes {
    /// Number of active clip planes (0 to [`IMOD_CLIPSIZE`]).
    pub count: i32,
    /// Bit flags controlling clip behaviour.
    pub flags: u32,
    /// Transpose/rotation flags for the clip matrix.
    pub trans: u32,
    /// Plane-select bits.
    pub plane: u32,
    /// Plane normals (one [`Ipoint`] per active plane, up to [`IMOD_CLIPSIZE`]).
    ///
    /// Each normal points toward the **kept** side of its plane.
    pub normal: Vec<Ipoint>,
    /// A point on each clip plane (one per active plane, up to [`IMOD_CLIPSIZE`]).
    pub point: Vec<Ipoint>,
}

impl Default for IclipPlanes {
    fn default() -> Self {
        let mut normal = Vec::with_capacity(IMOD_CLIPSIZE);
        let mut point = Vec::with_capacity(IMOD_CLIPSIZE);
        for _ in 0..IMOD_CLIPSIZE {
            normal.push(Ipoint {
                x: 0.0,
                y: 0.0,
                z: -1.0,
            });
            point.push(Ipoint::default());
        }
        IclipPlanes {
            count: 0,
            flags: 0,
            trans: 0,
            plane: 0,
            normal,
            point,
        }
    }
}

// ── Label types ──

/// A single label item within an [`Ilabel`] list.
///
/// Pairs a name with an index (typically a point or contour index).
#[derive(Debug, Clone, PartialEq)]
pub struct IlabelItem {
    /// Display name for this label item.
    pub name: String,
    /// Index this label refers to (e.g. point index within a contour).
    pub index: i32,
}

/// A label list that can belong to an object or contour.
///
/// Labels attach human-readable names to individual points or sub-regions.
/// The optional `name` is the label-group name; the `items` vec holds individual
/// labelled entries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ilabel {
    /// Optional group name for this label set.
    pub name: Option<String>,
    /// Individual label entries (point annotations, etc.).
    pub items: Vec<IlabelItem>,
}

// ── Generic storage ──

/// A single item in the IMOD general-purpose storage system.
///
/// Each record is 12 bytes on disk: a 16-bit type, 16 bits of flags, a 4-byte
/// `index` union and a 4-byte `value` union.  Both unions may hold an int or a
/// float; `value_i` and `value_f` are two views of the *same* four bytes and
/// must be kept consistent (the writers emit `value_i`'s bits).
#[derive(Debug, Clone, PartialEq)]
pub struct IstoreItem {
    /// Type of information (IMOD store types: 1 = colour change, 2 = fill
    /// colour, 3 = transparency, …, 10 = general float value, 11 = min/max).
    pub kind: u16,
    /// 16 bits of flags describing how `index` and `value` are encoded.
    pub flags: u16,
    /// Index union, interpreted as an int (point/contour/surface index).
    pub index: i32,
    /// Value union, interpreted as an int.
    pub value_i: i32,
    /// Value union, interpreted as a float.
    pub value_f: f32,
}

impl IstoreItem {
    /// Build an item whose value union holds `value` as a float.
    #[must_use]
    pub fn float(kind: u16, flags: u16, index: i32, value: f32) -> Self {
        IstoreItem {
            kind,
            flags,
            index,
            value_i: value.to_bits() as i32,
            value_f: value,
        }
    }

    /// Build an item whose value union holds `value` as an int.
    #[must_use]
    pub fn int(kind: u16, flags: u16, index: i32, value: i32) -> Self {
        IstoreItem {
            kind,
            flags,
            index,
            value_i: value,
            value_f: f32::from_bits(value as u32),
        }
    }
}

/// General-purpose storage container attached to a model, object, contour, or mesh.
///
/// IMOD uses this for application-specific metadata that doesn't fit into
/// the standard fields — e.g. custom properties from plug-ins.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Istore {
    /// Storage items (key–value pairs).
    pub items: Vec<IstoreItem>,
}

// ── Mesh parameters ──

/// Meshing parameters controlling automatic surface generation.
///
/// These are used by IMOD's mesh-generation algorithm and correspond
/// to the [`ID_MEPA`] chunk content.
#[derive(Debug, Clone, PartialEq)]
pub struct ImeshParams {
    /// Nine integer flags controlling meshing behaviour.
    pub flags: [i32; 9],
    /// Ten overlap thresholds for mesh generation (one per axis/direction).
    pub overlap: [f32; 10],
    /// Z-levels to skip when capping the mesh.
    pub cap_skip_zlist: Vec<f32>,
}

impl Default for ImeshParams {
    fn default() -> Self {
        ImeshParams {
            flags: [0; 9],
            overlap: [0.0; 10],
            cap_skip_zlist: Vec::new(),
        }
    }
}

// ── Mesh ──

/// Mesh flag marking a thickness mesh.
///
/// Thickness meshes are stored in [`Iobj::mesh`] but are not counted by
/// [`Iobj::meshsize`], which the binary object header uses for real meshes.
pub const IMOD_MESHFLAG_THICKNESS: u32 = 0x8000_0000;

/// A mesh: triangle/quad strips with vertex and index lists.
///
/// Vertices (`vert`) are 3D coordinates; indices (`list`) reference vertices.
/// Special sentinel values in the index list control primitive boundaries:
///
/// | Value | Meaning |
/// |-------|---------|
/// | `-1`  | End of list / end of strip |
/// | `-21` | Begin polygon (triangle/quad) |
/// | `-22` | End polygon |
/// | `-23` | Begin vertex/normal polygon pair |
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Imesh {
    /// Vertex coordinates (list of 3D points).
    pub vert: Vec<Ipoint>,
    /// Index list into `vert` (includes sentinel values for topology).
    pub list: Vec<i32>,
    /// Number of vertices (should equal `vert.len()`).
    pub vsize: i32,
    /// Length of the index list (should equal `list.len()`).
    pub lsize: i32,
    /// Mesh flags (bit field).
    pub flag: u32,
    /// Time index for time-series data.
    pub time: u16,
    /// Surface index this mesh belongs to.
    pub surf: u16,
    /// General-purpose storage attached to this mesh.
    pub store: Istore,
}

// ── Contour ──

/// A contour: a series of connected 3D points with optional per-point sizes.
///
/// Contours are the fundamental drawing primitive in IMOD.  They can represent
/// open paths (e.g. membrane traces) or closed polygons (e.g. object boundaries).
/// Per-point `sizes` allows variable-width display.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Icont {
    /// Point coordinates (in model/pixel coordinates).
    pub pts: Vec<Ipoint>,
    /// Number of points (should equal `pts.len()`).
    pub psize: i32,
    /// Contour bit flags.
    ///
    /// Common values:
    /// - `0x10` — scan-line pairs (contour stores line segments, not open/closed)
    /// - `0x08` — draw on all Z planes
    /// - `0x04` — wild contour (not confined to a single Z plane)
    pub flags: u32,
    /// Time index for time-series contour data (1-based when set; 0 = no time).
    pub time: i32,
    /// Surface index grouping contours within an object.
    pub surf: i32,
    /// Per-point sizes for variable-width display.
    ///
    /// When `Some`, the length must equal `pts.len()`.  A value of `-1.0` means
    /// "use default size" for that point.
    pub sizes: Option<Vec<f32>>,
    /// Optional label attached to this contour.
    pub label: Option<Ilabel>,
    /// General-purpose storage attached to this contour.
    pub store: Istore,
}

// ── Object flags ──

/// Draw contour as open (not closed to the first point).
pub const IMOD_OBJFLAG_OPEN: u32 = 0x001;
/// Fill contour polygons with colour.
pub const IMOD_OBJFLAG_FILL: u32 = 0x002;
/// Display as scattered points rather than connected contours.
pub const IMOD_OBJFLAG_SCAT: u32 = 0x004;
/// Flip surface normals (inside-out rendering).
pub const IMOD_OBJFLAG_OUT: u32 = 0x008;
/// Draw mesh in 3-D view.
pub const IMOD_OBJFLAG_MESH: u32 = 0x010;
/// Hide lines in 3-D mode (surface-only display).
pub const IMOD_OBJFLAG_NOLINE: u32 = 0x020;
/// Light both sides of surfaces.
pub const IMOD_OBJFLAG_TWO_SIDE: u32 = 0x040;
/// Use fill colour (from `fillred`/`fillgreen`/`fillblue`) for polygons.
pub const IMOD_OBJFLAG_FCOLOR: u32 = 0x080;
/// Object is hidden (not displayed).
pub const IMOD_OBJFLAG_OFF: u32 = 0x100;
/// Draw the object's label text in the model window.
pub const IMOD_OBJFLAG_DRAW_LABEL: u32 = 0x200;
/// Scale line width with zoom level.
pub const IMOD_OBJFLAG_SCALE_WDTH: u32 = 0x400;
/// Object contours have time indices.
pub const IMOD_OBJFLAG_TIME: u32 = 0x800;
/// Use the `valblack` / `valwhite` range for colour mapping.
pub const IMOD_OBJFLAG_USE_VALUE: u32 = 0x1000;
/// Use material colour (from `ambient`/`diffuse`/`specular`) for display.
pub const IMOD_OBJFLAG_MCOLOR: u32 = 0x2000;
/// Use fill colour for individual points.
pub const IMOD_OBJFLAG_FCOLOR_PNT: u32 = 0x4000;
/// Display points on every Z section, not only the current one.
pub const IMOD_OBJFLAG_PNT_ON_SEC: u32 = 0x8000;
/// Enable anti-aliased point/line drawing.
pub const IMOD_OBJFLAG_ANTI_ALIAS: u32 = 0x10000;

// ── Object ──

/// A model object: contains contours, meshes, material properties, and clips.
///
/// Objects are the top-level grouping unit within a model.  Each object has
/// its own display settings (colour, line width, material, clip planes, etc.)
/// and holds a list of contours and meshes.
#[derive(Debug, Clone, PartialEq)]
pub struct Iobj {
    /// Object name (max [`IOBJ_STRSIZE`] bytes when serialised).
    pub name: String,
    /// Extra integer array (16 entries, padded to 64 bytes in the binary format).
    ///
    /// In the IMOD C struct this is a fixed-size `int extra[16]` field used for
    /// backward-compatible extensions.  Most entries are zero; the first few may
    /// carry contour count, flags, axis, and draw mode on older files.
    pub extra: Vec<i32>,
    /// Contours belonging to this object.
    pub cont: Vec<Icont>,
    /// Meshes belonging to this object.
    pub mesh: Vec<Imesh>,
    /// Number of contours (should track `cont.len()`).
    pub contsize: i32,
    /// Number of real meshes — thickness meshes ([`IMOD_MESHFLAG_THICKNESS`])
    /// live in `mesh` but are not counted here.
    pub meshsize: i32,
    /// Surface count for mesh subdivision.
    pub surfsize: i32,
    /// Object bit flags (see [`IMOD_OBJFLAG_OPEN`] etc.).
    pub flags: u32,
    /// Slice axis: `0` = Z (default), `1` = Y, `2` = X.
    pub axis: i32,
    /// 3-D drawing mode (`1` = filled, `2` = mesh, etc.).
    pub drawmode: i32,
    /// Object colour — red component in `[0, 1]`.
    pub red: f32,
    /// Object colour — green component in `[0, 1]`.
    pub green: f32,
    /// Object colour — blue component in `[0, 1]`.
    pub blue: f32,
    /// Point-draw size (radius in pixels).
    pub pdrawsize: i32,
    /// Symbol shape for points (`0` = circle, `1` = square, etc.).
    pub symbol: u8,
    /// Symbol size multiplier.
    pub symsize: u8,
    /// Line width for 2-D display (pixels).
    pub linewidth2: u8,
    /// Line width for 3-D display (pixels).
    pub linewidth: u8,
    /// Line style (`0` = solid, `1` = dashed, etc.).
    pub linesty: u8,
    /// Symbol flags (bit field for symbol drawing options).
    pub symflags: u8,
    /// Symbol padding byte (reserved).
    pub sympad: u8,
    /// Object transparency (`0` = opaque, `255` = fully transparent).
    pub trans: u8,
    /// Material ambient intensity (`0`–`255`).
    pub ambient: u8,
    /// Material diffuse intensity (`0`–`255`).
    pub diffuse: u8,
    /// Material specular intensity (`0`–`255`).
    pub specular: u8,
    /// Material shininess exponent (`0`–`255`).
    pub shininess: u8,
    /// Fill colour — red component (`0`–`255`).
    pub fillred: u8,
    /// Fill colour — green component (`0`–`255`).
    pub fillgreen: u8,
    /// Fill colour — blue component (`0`–`255`).
    pub fillblue: u8,
    /// Mesh quality / subdivision level.
    pub quality: u8,
    /// Material flags word 2 (extended material properties).
    pub mat2: i32,
    /// Black (low) value for colour-mapped display.
    pub valblack: u8,
    /// White (high) value for colour-mapped display.
    pub valwhite: u8,
    /// Material flags word 2 as a byte-sized value (legacy field).
    pub matflags2: i32,
    /// Mesh thickness in pixels (when rendered as thickened mesh).
    pub mesh_thickness: u8,
    /// Clipping planes applied to this object.
    pub clips: IclipPlanes,
    /// Optional label for this object.
    pub label: Option<Ilabel>,
    /// Optional meshing parameters for automatic surface generation.
    pub mesh_param: Option<ImeshParams>,
    /// General-purpose storage attached to this object.
    pub store: Istore,
}

impl Iobj {
    /// Iterate over every point in this object with its indices.
    ///
    /// Yields `(contour_index, point_index, &Ipoint)`.
    #[must_use]
    pub fn points(&self) -> IobjPointsIter<'_> {
        IobjPointsIter {
            cont_idx: 0,
            pt_idx: 0,
            obj: self,
        }
    }
}

impl Default for Iobj {
    fn default() -> Self {
        Iobj {
            name: String::new(),
            extra: vec![0; IOBJ_EXSIZE],
            cont: Vec::new(),
            mesh: Vec::new(),
            contsize: 0,
            meshsize: 0,
            surfsize: 0,
            flags: IMOD_OBJFLAG_DRAW_LABEL | IMOD_OBJFLAG_SCALE_WDTH,
            axis: 0,
            drawmode: 1,
            red: 0.5,
            green: 0.5,
            blue: 0.5,
            pdrawsize: 0,
            symbol: 0,
            symsize: 3,
            linewidth2: 1,
            linewidth: 1,
            linesty: 0,
            symflags: 0,
            sympad: 0,
            trans: 0,
            ambient: 102,
            diffuse: 255,
            specular: 127,
            shininess: 4,
            fillred: 0,
            fillgreen: 0,
            fillblue: 0,
            quality: 0,
            mat2: 0,
            valblack: 0,
            valwhite: 255,
            matflags2: 0,
            mesh_thickness: 0,
            clips: IclipPlanes::default(),
            label: None,
            mesh_param: None,
            store: Istore::default(),
        }
    }
}

// ── Slicer angles ──

/// Slicer angle/time data from the IMOD slicer window.
///
/// Each entry records a rotation angle and centre position at a given time point,
/// used for controlling the oblique-slicer tool.
#[derive(Debug, Clone, PartialEq)]
pub struct SlicerAngles {
    /// Time point index.
    pub time: i32,
    /// Three rotation angles (pitch, yaw, roll in degrees).
    pub angles: [f32; 3],
    /// Rotation centre in model coordinates.
    pub center: Ipoint,
    /// Label identifying this angle set (max [`ANGLE_STRSIZE`] bytes).
    pub label: String,
}

impl Default for SlicerAngles {
    fn default() -> Self {
        SlicerAngles {
            time: 0,
            angles: [0.0; 3],
            center: Ipoint::default(),
            label: String::new(),
        }
    }
}

// ── Reference image ──

/// Reference image transforms for image alignment.
///
/// Used when a model is transformed relative to its original image stack
/// (e.g. after alignment or rotation in the IMOD tilt-series workflow).
/// Serialised as the 72-byte `MINX` chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct IrefImage {
    /// Old scale values.  IMOD marks these as unused in the file; they are
    /// kept only so a read/write cycle is lossless.
    pub oscale: Ipoint,
    /// Original translation (before alignment).
    pub otrans: Ipoint,
    /// Original rotation (before alignment).
    pub orot: Ipoint,
    /// Current scale factors applied to the image relative to the reference.
    pub cscale: Ipoint,
    /// Current translation applied to the image relative to the reference.
    pub ctrans: Ipoint,
    /// Current rotation applied to the image relative to the reference.
    pub crot: Ipoint,
}

impl Default for IrefImage {
    fn default() -> Self {
        IrefImage {
            oscale: Ipoint::default(),
            otrans: Ipoint::default(),
            orot: Ipoint::default(),
            cscale: Ipoint {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            ctrans: Ipoint::default(),
            crot: Ipoint::default(),
        }
    }
}

// ── View ──

/// A camera/view configuration.
///
/// Stores the perspective, orientation, and clip settings for one saved
/// camera position in the 3-D viewer.
#[derive(Debug, Clone, PartialEq)]
pub struct Iview {
    /// Vertical field of view in degrees.
    pub fovy: f32,
    /// Viewing radius (in model units).
    pub rad: f32,
    /// Display aspect ratio (width / height).
    pub aspect: f32,
    /// Near clipping plane distance.
    pub cnear: f32,
    /// Far clipping plane distance.
    pub cfar: f32,
    /// Camera rotation (Euler angles in degrees).
    pub rot: Ipoint,
    /// Camera translation in model coordinates.
    pub trans: Ipoint,
    /// Camera scale factors per axis.
    pub scale: Ipoint,
    /// World-mode flags controlling light and coordinate-space settings.
    ///
    /// Default is `0x0010` (`VIEW_WORLD_LIGHT`).
    pub world: u32,
    /// 4×4 view matrix (row-major, identity = default).
    pub mat: [f32; 16],
    /// View label (max [`VIEW_STRSIZE`] bytes).
    pub label: String,
    /// X position of the light source.
    pub lightx: f32,
    /// Y position of the light source.
    pub lighty: f32,
    /// Z position of the light source / focal plane distance.
    pub plax: f32,
    /// Depth-cue start distance (where dimming begins).
    pub dcstart: f32,
    /// Depth-cue end distance (where dimming is complete).
    pub dcend: f32,
    /// Clip planes applied to this view.
    pub clips: IclipPlanes,
    /// Per-object view override data (raw bytes for each object).
    pub objview: Vec<u8>,
    /// Number of object-view overrides.
    pub objvsize: i32,
}

impl Default for Iview {
    fn default() -> Self {
        let mut mat = [0.0f32; 16];
        mat[0] = 1.0;
        mat[5] = 1.0;
        mat[10] = 1.0;
        mat[15] = 1.0;
        Iview {
            fovy: 0.0,
            rad: 1.0,
            aspect: 1.0,
            cnear: 0.0,
            cfar: 1.0,
            rot: Ipoint::default(),
            trans: Ipoint::default(),
            scale: Ipoint {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            world: 0x0010, // VIEW_WORLD_LIGHT
            mat,
            label: String::new(),
            lightx: 0.0,
            lighty: 0.0,
            plax: 5.0,
            dcstart: 0.0,
            dcend: 1.0,
            clips: IclipPlanes::default(),
            objview: Vec::new(),
            objvsize: 0,
        }
    }
}

// ── Model flags ──

/// Model has been flipped in Y and Z (image orientation flag).
pub const IMODF_FLIPYZ: u32 = 0x0001;
/// File was saved as "new to 3dmod" format (IMOD ≥ 4.0).
pub const IMODF_NEW_TO_3DMOD: u32 = 0x0002;
/// Tilt-series alignment is valid.
pub const IMODF_TILTOK: u32 = 0x0004;
/// The old transform origin is relative to the image centre.
pub const IMODF_OTRANS_ORIGIN: u32 = 0x0008;
/// Z values stored as `z - 0.5` (IMOD convention for pixel centres).
pub const IMODF_Z_FROM_MINUSPT5: u32 = 0x0010;
/// Material block 1 stores byte values (not integers).
pub const IMODF_MAT1_IS_BYTES: u32 = 0x0020;
/// Model supports multiple clip planes per object.
pub const IMODF_MULTIPLE_CLIP: u32 = 0x0040;
/// Model stores mesh thickness data.
pub const IMODF_HAS_MESH_THICK: u32 = 0x0080;
/// Image was rotated 90° around X when loaded.
pub const IMODF_ROT90X: u32 = 0x0100;

// ── Top-level model ──

/// The top-level IMOD model structure.
///
/// A model holds a list of objects, image dimensions, coordinate transforms,
/// view settings, slicer angles, and general-purpose storage.
///
/// ## Round-trip note
///
/// The binary writer always ORs the flags
/// [`IMODF_MAT1_IS_BYTES`] | [`IMODF_MULTIPLE_CLIP`] | [`IMODF_HAS_MESH_THICK`]
/// into the stored value, matching the behaviour of the IMOD C library
/// (`imodel_write`).  After a write–read cycle, these three flag bits will
/// always be set regardless of their original value.
#[derive(Debug, Clone, PartialEq)]
pub struct Imod {
    /// Model name (max `IMOD_STRSIZE` bytes when serialised).
    /// Default is `"IMOD-NewModel"`.
    pub name: String,
    /// List of objects in this model.
    pub obj: Vec<Iobj>,
    /// Number of objects (should track `obj.len()`).
    pub objsize: i32,
    /// Model-level bit flags (see [`IMODF_FLIPYZ`] etc.).
    pub flags: u32,
    /// Default 3-D drawing mode for new objects.
    pub drawmode: i32,
    /// GUI mouse mode at save time.
    pub mousemode: i32,
    /// Black (low) image level for display mapping.
    pub blacklevel: i32,
    /// White (high) image level for display mapping.
    pub whitelevel: i32,
    /// Image width in pixels (X dimension).
    pub xmax: i32,
    /// Image height in pixels (Y dimension).
    pub ymax: i32,
    /// Image depth in pixels / slices (Z dimension).
    pub zmax: i32,
    /// X offset applied to model coordinates (in pixels).
    pub xoffset: f32,
    /// Y offset applied to model coordinates.
    pub yoffset: f32,
    /// Z offset applied to model coordinates.
    pub zoffset: f32,
    /// X scale factor applied to model coordinates.
    pub xscale: f32,
    /// Y scale factor applied to model coordinates.
    pub yscale: f32,
    /// Z scale factor applied to model coordinates.
    pub zscale: f32,
    /// Currently selected object/contour/point index.
    pub cindex: Iindex,
    /// Current time index for time-series data.
    pub ctime: i32,
    /// Maximum time index across all objects.
    pub tmax: i32,
    /// Pixel size in physical units (e.g. nanometres per pixel).
    pub pixsize: f32,
    /// Units flag: `0` = unspecified, `1` = mm, `2` = µm, `3` = nm.
    pub units: i32,
    /// Checksum (unused in practice, written as 0).
    pub csum: u32,
    /// Model rotation angle α (Euler / scene-rotation angle).
    pub alpha: f32,
    /// Model rotation angle β.
    pub beta: f32,
    /// Model rotation angle γ.
    pub gamma: f32,
    /// Saved camera views.
    pub view: Vec<Iview>,
    /// Index of the currently active view.
    pub cview: i32,
    /// Number of views (should track `view.len()`).
    pub viewsize: i32,
    /// Index of the currently selected object group.
    ///
    /// Not part of the binary chunk format — this value is not serialised.
    pub cur_obj_group: i32,
    /// Index of the currently selected mesh surface.
    ///
    /// Not part of the binary chunk format — this value is not serialised.
    pub cur_mesh_surf: i32,
    /// X/Y binning factor (for montage / large-image support).
    ///
    /// Not part of the binary chunk format — this value is not serialised.
    pub xybin: i32,
    /// Z binning factor.
    ///
    /// Not part of the binary chunk format — this value is not serialised.
    pub zbin: i32,
    /// Optional reference-image transforms.
    pub ref_image: Option<IrefImage>,
    /// Slicer angle/time records.
    pub slicer_angles: Vec<SlicerAngles>,
    /// General-purpose storage attached to this model.
    pub store: Istore,
}

impl Default for Imod {
    fn default() -> Self {
        Imod {
            name: "IMOD-NewModel".to_string(),
            obj: Vec::new(),
            objsize: 0,
            flags: IMODF_NEW_TO_3DMOD | IMODF_Z_FROM_MINUSPT5,
            drawmode: 1,
            mousemode: 0,
            blacklevel: 0,
            whitelevel: 255,
            xmax: 1,
            ymax: 1,
            zmax: 1,
            xoffset: 0.0,
            yoffset: 0.0,
            zoffset: 0.0,
            xscale: 1.0,
            yscale: 1.0,
            zscale: 1.0,
            cindex: Iindex::default(),
            ctime: 0,
            tmax: 0,
            pixsize: 1.0,
            units: 0,
            csum: 0,
            alpha: 0.0,
            beta: 0.0,
            gamma: 0.0,
            view: Vec::new(),
            cview: 0,
            viewsize: 0,
            cur_obj_group: -1,
            cur_mesh_surf: -1,
            xybin: 1,
            zbin: 1,
            ref_image: None,
            slicer_angles: Vec::new(),
            store: Istore::default(),
        }
    }
}

impl Imod {
    /// Iterate over every point in the model with its indices.
    ///
    /// Yields `(object_index, contour_index, point_index, &Ipoint)`.
    ///
    /// ```rust
    /// use imodfile::{Imod, Iobj, Icont, Ipoint};
    /// let mut model = Imod::default();
    /// model.obj.push(Iobj {
    ///     name: "test".into(),
    ///     cont: vec![Icont {
    ///         psize: 2,
    ///         pts: vec![
    ///             Ipoint { x: 1.0, y: 2.0, z: 3.0 },
    ///             Ipoint { x: 4.0, y: 5.0, z: 6.0 },
    ///         ],
    ///         ..Icont::default()
    ///     }],
    ///     ..Iobj::default()
    /// });
    /// for (oi, ci, pi, pt) in model.points() {
    ///     println!("obj {oi} cont {ci} pt {pi}: {} {} {}", pt.x, pt.y, pt.z);
    /// }
    /// assert_eq!(model.points().count(), 2);
    /// ```
    #[must_use]
    pub fn points(&self) -> ImodPointsIter<'_> {
        ImodPointsIter {
            obj_idx: 0,
            cont_idx: 0,
            pt_idx: 0,
            model: self,
        }
    }

    /// Open a model file by path, auto-detecting binary vs ASCII format.
    ///
    /// This is the simplest way to read a model:
    ///
    /// ```no_run
    /// use imodfile::Imod;
    /// let model = Imod::load("model.mod").unwrap();
    /// println!("{} objects", model.obj.len());
    /// ```
    ///
    /// Files that do not start with the `IMOD` magic bytes — including files
    /// shorter than four bytes — are parsed as ASCII.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::ImodError::Io`] if the file cannot be opened,
    /// [`crate::error::ImodError::InvalidMagic`] if the format is not recognised,
    /// or [`crate::error::ImodError::CorruptData`] if the file is truncated or malformed.
    pub fn load(path: impl AsRef<std::path::Path>) -> crate::error::ImodResult<Self> {
        let path = path.as_ref();
        let file = std::fs::File::open(path).map_err(|e| {
            crate::error::ImodError::Io(std::io::Error::new(
                e.kind(),
                format!("cannot open {}: {}", path.display(), e),
            ))
        })?;
        let mut reader = std::io::BufReader::new(file);

        // Peek at the magic bytes: anything that is not a binary model (including
        // files too short to hold a magic number) is tried as ASCII.
        let mut magic = [0u8; 4];
        let is_binary = match reader.read_exact(&mut magic) {
            Ok(()) => u32::from_be_bytes(magic) == ID_IMOD,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => false,
            Err(e) => return Err(crate::error::ImodError::Io(e)),
        };
        reader.rewind().map_err(crate::error::ImodError::Io)?;

        if is_binary {
            crate::binary::read_binary(&mut reader)
        } else {
            crate::ascii::read_ascii(&mut reader)
        }
    }

    /// Save model to a file path.  Uses binary format unless the path
    /// ends with `.txt` or `.ascii` (case-insensitive), then ASCII.
    ///
    /// ```no_run
    /// use imodfile::Imod;
    /// let model = Imod::load("input.mod").unwrap();
    /// model.save("output.mod").unwrap();
    /// model.save("output.txt").unwrap();   // ASCII
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::ImodError::Io`] if the file cannot be created or written.
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> crate::error::ImodResult<()> {
        let path = path.as_ref();
        let file = std::fs::File::create(path).map_err(|e| {
            crate::error::ImodError::Io(std::io::Error::new(
                e.kind(),
                format!("cannot create {}: {}", path.display(), e),
            ))
        })?;
        let want_ascii = path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("txt") || ext.eq_ignore_ascii_case("ascii")
        });
        let mut writer = std::io::BufWriter::new(file);
        if want_ascii {
            crate::ascii::write_ascii(&mut writer, self)
        } else {
            crate::binary::write_binary(&mut writer, self)
        }
    }

    /// Write all contour points to a text file, one `x y z` per line
    /// with empty rows between contours.
    ///
    /// ```no_run
    /// use imodfile::Imod;
    /// let model = Imod::load("model.mod").unwrap();
    /// model.save_points("points.txt").unwrap();
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`std::io::Error`] if the file cannot be created or written.
    pub fn save_points(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        let mut writer = std::io::BufWriter::new(file);
        self.write_points(&mut writer)?;
        writer.flush()
    }

    /// Return all points from all objects/contours, one point per line.
    ///
    /// Every contour is separated from the previous one by an empty row,
    /// including the first contour of each object after the first.  Each line
    /// is `x y z`.  Scattered-point objects use the same format as regular
    /// contours.
    ///
    /// ```
    /// use imodfile::{Imod, Iobj, Icont, Ipoint};
    /// let mut model = Imod::default();
    /// model.obj.push(Iobj {
    ///     name: "test".into(),
    ///     cont: vec![Icont {
    ///         psize: 2,
    ///         pts: vec![
    ///             Ipoint { x: 1.0, y: 2.0, z: 3.0 },
    ///             Ipoint { x: 4.0, y: 5.0, z: 6.0 },
    ///         ],
    ///         ..Icont::default()
    ///     }],
    ///     ..Iobj::default()
    /// });
    /// let out = model.to_points();
    /// assert!(out.starts_with("1 2 3"));
    /// assert!(out.contains("4 5 6"));
    /// ```
    #[must_use]
    pub fn to_points(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let mut first = true;
        for obj in &self.obj {
            for cont in &obj.cont {
                if !first {
                    out.push('\n');
                }
                first = false;
                for pt in &cont.pts {
                    let _ = writeln!(out, "{} {} {}", pt.x, pt.y, pt.z);
                }
            }
        }
        out
    }

    /// Write all points from all objects/contours to a writer.
    ///
    /// Every contour is separated from the previous one by an empty row.
    ///
    /// ```
    /// use std::io::Cursor;
    /// use imodfile::{Imod, Iobj, Icont, Ipoint};
    /// let mut model = Imod::default();
    /// model.obj.push(Iobj {
    ///     name: "test".into(),
    ///     cont: vec![Icont {
    ///         psize: 1,
    ///         pts: vec![Ipoint { x: 7.0, y: 8.0, z: 9.0 }],
    ///         ..Icont::default()
    ///     }],
    ///     ..Iobj::default()
    /// });
    /// let mut buf = Vec::new();
    /// model.write_points(&mut Cursor::new(&mut buf)).unwrap();
    /// assert!(String::from_utf8_lossy(&buf).contains("7 8 9"));
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`std::io::Error`] if writing to `writer` fails.
    pub fn write_points<W: std::io::Write>(&self, writer: &mut W) -> std::io::Result<()> {
        let mut first = true;
        for obj in &self.obj {
            for cont in &obj.cont {
                if !first {
                    writeln!(writer)?;
                }
                first = false;
                for pt in &cont.pts {
                    writeln!(writer, "{} {} {}", pt.x, pt.y, pt.z)?;
                }
            }
        }
        Ok(())
    }
}
