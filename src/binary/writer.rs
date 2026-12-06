//! Binary IMOD format writer.
//!
//! All integer and float values are stored in **big-endian** byte order
//! (per the IMOD binary specification).
//! The file is structured as a sequence of tagged chunks, each with a 4-byte
//! ID and a 4-byte data-size, followed by the chunk's payload.

use std::io::Write;

use crate::chunk_ids::*;
use crate::error::{ImodError, ImodResult};
use crate::model::*;

// ═════════════════════════════════════════════════════════════════════════════
//  Helper I/O traits
// ═════════════════════════════════════════════════════════════════════════════

trait WriteImod: Write {
    fn write_u32(&mut self, v: u32) -> ImodResult<()> {
        self.write_all(&v.to_be_bytes())?;
        Ok(())
    }

    fn write_i32(&mut self, v: i32) -> ImodResult<()> {
        self.write_all(&v.to_be_bytes())?;
        Ok(())
    }

    fn write_f32(&mut self, v: f32) -> ImodResult<()> {
        self.write_all(&v.to_be_bytes())?;
        Ok(())
    }

    fn write_u16(&mut self, v: u16) -> ImodResult<()> {
        self.write_all(&v.to_be_bytes())?;
        Ok(())
    }

    fn write_u8(&mut self, v: u8) -> ImodResult<()> {
        self.write_all(&[v])?;
        Ok(())
    }

    fn write_i32s(&mut self, v: &[i32]) -> ImodResult<()> {
        for &val in v {
            self.write_i32(val)?;
        }
        Ok(())
    }

    fn write_f32s(&mut self, v: &[f32]) -> ImodResult<()> {
        for &val in v {
            self.write_f32(val)?;
        }
        Ok(())
    }

    fn write_bytes(&mut self, data: &[u8]) -> ImodResult<()> {
        self.write_all(data)?;
        Ok(())
    }

    fn write_padded_string(&mut self, s: &str, len: usize) -> ImodResult<()> {
        let mut buf = vec![0u8; len];
        let bytes = s.as_bytes();
        let copy_len = bytes.len().min(len);
        buf[..copy_len].copy_from_slice(&bytes[..copy_len]);
        self.write_all(&buf)?;
        Ok(())
    }
}

impl<T: Write> WriteImod for T {}

/// Convert a collection length to the `i32` count stored in the file.
fn count(len: usize, what: &str) -> ImodResult<i32> {
    i32::try_from(len)
        .map_err(|_| ImodError::CorruptData(format!("{what} count {len} does not fit in i32")))
}

/// Convert a byte length to the `u32` chunk size stored in the file.
fn byte_size(len: usize, what: &str) -> ImodResult<u32> {
    u32::try_from(len)
        .map_err(|_| ImodError::CorruptData(format!("{what} size {len} does not fit in u32")))
}

/// Write an IMOD model to a binary writer.
///
/// All integers and floats are written in big-endian byte order as a chunked
/// structure.  Counts stored in the file (`objsize`, `contsize`, `psize`,
/// `vsize`, `lsize`, chunk sizes) are always derived from the corresponding
/// vectors, so the written file stays self-consistent even when the cached
/// `*size` fields of the model are stale.
///
/// For file-path convenience see [`Imod::save`].
///
/// # Notes
///
/// The writer always ORs the flags
/// [`IMODF_MAT1_IS_BYTES`] | [`IMODF_MULTIPLE_CLIP`] | [`IMODF_HAS_MESH_THICK`]
/// into the stored flags, matching the behaviour of the IMOD C library
/// (`imodel_write`).
///
/// # Errors
///
/// Returns [`crate::error::ImodError::Io`] if the write fails, or
/// [`crate::error::ImodError::CorruptData`] if a collection is too large to
/// describe with an `i32` count.
pub fn write_binary<W: Write>(writer: &mut W, model: &Imod) -> ImodResult<()> {
    // Set writing flags (same as C imodel_write: mod->flags |= IMODF_MAT1_IS_BYTES | ...)
    let write_flags =
        model.flags | IMODF_MAT1_IS_BYTES | IMODF_MULTIPLE_CLIP | IMODF_HAS_MESH_THICK;

    // Magic + version
    writer.write_u32(ID_IMOD)?;
    writer.write_u32(ID_VERSION_V12)?;

    // Name
    writer.write_padded_string(&model.name, IMOD_STRSIZE)?;

    // 9 ints
    writer.write_i32s(&[
        model.xmax,
        model.ymax,
        model.zmax,
        count(model.obj.len(), "object")?,
        write_flags as i32,
        model.drawmode,
        model.mousemode,
        model.blacklevel,
        model.whitelevel,
    ])?;

    // 6 floats: offsets + scales
    writer.write_f32s(&[
        model.xoffset,
        model.yoffset,
        model.zoffset,
        model.xscale,
        model.yscale,
        model.zscale,
    ])?;

    // 5 ints: cindex + ctime + tmax
    writer.write_i32s(&[
        model.cindex.object,
        model.cindex.contour,
        model.cindex.point,
        model.ctime,
        model.tmax,
    ])?;

    writer.write_f32(model.pixsize)?;
    writer.write_i32(model.units)?;
    writer.write_u32(model.csum)?;

    writer.write_f32s(&[model.alpha, model.beta, model.gamma])?;

    // Reference image transforms
    if let Some(ref ref_img) = model.ref_image {
        write_ref_image(writer, ref_img)?;
    }

    // Objects
    for obj in &model.obj {
        write_object(writer, obj)?;
    }

    // Views (each followed by optional MCLP clip chunk)
    for view in &model.view {
        write_view(writer, view)?;
        if view.clips.count > 0 {
            write_view_clip(writer, &view.clips)?;
        }
    }

    // Current view index, stored as a 4-byte VIEW chunk
    if model.cview != 0 {
        writer.write_u32(ID_VIEW)?;
        writer.write_u32(4)?;
        writer.write_i32(model.cview)?;
    }

    // Slicer angles
    for slan in &model.slicer_angles {
        write_slicer_angles(writer, slan)?;
    }

    // Model store
    if !model.store.items.is_empty() {
        write_store(writer, ID_MOST, &model.store)?;
    }

    // End marker
    writer.write_u32(ID_IEOF)?;
    writer.flush()?;
    Ok(())
}

fn write_ref_image<W: WriteImod>(writer: &mut W, ref_img: &IrefImage) -> ImodResult<()> {
    writer.write_u32(ID_MINX)?;
    writer.write_u32(SIZE_MINX)?;
    writer.write_f32s(&[
        ref_img.oscale.x,
        ref_img.oscale.y,
        ref_img.oscale.z,
        ref_img.otrans.x,
        ref_img.otrans.y,
        ref_img.otrans.z,
        ref_img.orot.x,
        ref_img.orot.y,
        ref_img.orot.z,
        ref_img.cscale.x,
        ref_img.cscale.y,
        ref_img.cscale.z,
        ref_img.ctrans.x,
        ref_img.ctrans.y,
        ref_img.ctrans.z,
        ref_img.crot.x,
        ref_img.crot.y,
        ref_img.crot.z,
    ])?;
    Ok(())
}

fn write_object<W: WriteImod>(writer: &mut W, obj: &Iobj) -> ImodResult<()> {
    writer.write_u32(ID_OBJT)?;
    writer.write_padded_string(&obj.name, IOBJ_STRSIZE)?;

    // The extra block is a fixed-size array in the C struct: pad or truncate.
    for i in 0..IOBJ_EXSIZE {
        writer.write_i32(obj.extra.get(i).copied().unwrap_or(0))?;
    }
    writer.write_i32(count(obj.cont.len(), "contour")?)?;
    writer.write_u32(obj.flags)?;
    writer.write_i32(obj.axis)?;
    writer.write_i32(obj.drawmode)?;

    writer.write_f32(obj.red)?;
    writer.write_f32(obj.green)?;
    writer.write_f32(obj.blue)?;
    writer.write_i32(obj.pdrawsize)?;

    // 8 symbol bytes
    writer.write_u8(obj.symbol)?;
    writer.write_u8(obj.symsize)?;
    writer.write_u8(obj.linewidth2)?;
    writer.write_u8(obj.linewidth)?;
    writer.write_u8(obj.linesty)?;
    writer.write_u8(obj.symflags)?;
    writer.write_u8(obj.sympad)?;
    writer.write_u8(obj.trans)?;

    // Number of real (non-thickness) meshes; thickness meshes follow in the
    // MESH chunks but are not counted here.
    let num_real = obj
        .mesh
        .iter()
        .filter(|m| m.flag & IMOD_MESHFLAG_THICKNESS == 0)
        .count();
    writer.write_i32(count(num_real, "mesh")?)?;
    writer.write_i32(obj.surfsize)?;

    // Object label
    if let Some(ref label) = obj.label {
        write_label(writer, ID_OLBL, label)?;
    }

    // Contours
    for cont in &obj.cont {
        write_contour(writer, cont)?;
    }

    // Meshes
    for mesh in &obj.mesh {
        write_mesh(writer, mesh)?;
    }

    // Clip planes
    if obj.clips.count > 0 {
        write_clip_planes(writer, &obj.clips)?;
    }

    // Material
    writer.write_u32(ID_IMAT)?;
    writer.write_u32(SIZE_IMAT)?;
    // 4 bytes: ambient, diffuse, specular, shininess
    writer.write_u8(obj.ambient)?;
    writer.write_u8(obj.diffuse)?;
    writer.write_u8(obj.specular)?;
    writer.write_u8(obj.shininess)?;
    // 4 bytes: fillred, fillgreen, fillblue, quality
    writer.write_u8(obj.fillred)?;
    writer.write_u8(obj.fillgreen)?;
    writer.write_u8(obj.fillblue)?;
    writer.write_u8(obj.quality)?;
    // 4 bytes: mat2
    writer.write_i32(obj.mat2)?;
    // 4 bytes: valblack, valwhite, matflags2 as byte, mesh_thickness
    writer.write_u8(obj.valblack)?;
    writer.write_u8(obj.valwhite)?;
    writer.write_u8(obj.matflags2 as u8)?;
    writer.write_u8(obj.mesh_thickness)?;

    // Mesh params
    if let Some(ref mp) = obj.mesh_param {
        writer.write_u32(ID_MEPA)?;
        writer.write_u32(SIZE_MEPA)?;
        for &f in &mp.flags {
            writer.write_i32(f)?;
        }
        for &f in &mp.overlap {
            writer.write_f32(f)?;
        }

        if !mp.cap_skip_zlist.is_empty() {
            writer.write_u32(ID_SKLI)?;
            writer.write_u32(byte_size(mp.cap_skip_zlist.len() * 4, "skip list")?)?;
            for &v in &mp.cap_skip_zlist {
                writer.write_f32(v)?;
            }
        }
    }

    // Object store
    if !obj.store.items.is_empty() {
        write_store(writer, ID_OBST, &obj.store)?;
    }

    Ok(())
}

fn write_contour<W: WriteImod>(writer: &mut W, cont: &Icont) -> ImodResult<()> {
    writer.write_u32(ID_CONT)?;
    writer.write_i32(count(cont.pts.len(), "contour point")?)?;
    writer.write_u32(cont.flags)?;
    writer.write_i32(cont.time)?;
    writer.write_i32(cont.surf)?;

    // Points as 3 floats each
    for pt in &cont.pts {
        writer.write_f32(pt.x)?;
        writer.write_f32(pt.y)?;
        writer.write_f32(pt.z)?;
    }

    // Label
    if let Some(ref label) = cont.label {
        write_label(writer, ID_LABL, label)?;
    }

    // Point sizes — an empty list carries no information and would come back
    // as `None`, so it is not written.
    if let Some(sizes) = cont.sizes.as_ref().filter(|sizes| !sizes.is_empty()) {
        writer.write_u32(ID_SIZE)?;
        writer.write_u32(byte_size(sizes.len() * 4, "contour sizes")?)?;
        for &s in sizes {
            writer.write_f32(s)?;
        }
    }

    // Contour store
    if !cont.store.items.is_empty() {
        write_store(writer, ID_COST, &cont.store)?;
    }

    Ok(())
}

fn write_mesh<W: WriteImod>(writer: &mut W, mesh: &Imesh) -> ImodResult<()> {
    writer.write_u32(ID_MESH)?;
    writer.write_i32(count(mesh.vert.len(), "mesh vertex")?)?;
    writer.write_i32(count(mesh.list.len(), "mesh index")?)?;
    writer.write_u32(mesh.flag)?;
    writer.write_u16(mesh.time)?;
    writer.write_u16(mesh.surf)?;

    // Vertices as 3 floats each
    for pt in &mesh.vert {
        writer.write_f32(pt.x)?;
        writer.write_f32(pt.y)?;
        writer.write_f32(pt.z)?;
    }

    // Index list
    for &idx in &mesh.list {
        writer.write_i32(idx)?;
    }

    // Mesh store
    if !mesh.store.items.is_empty() {
        write_store(writer, ID_MEST, &mesh.store)?;
    }

    Ok(())
}

fn write_label<W: WriteImod>(writer: &mut W, tag: u32, label: &Ilabel) -> ImodResult<()> {
    writer.write_u32(tag)?;

    // Calculate padded label name length
    let name_bytes = label.name.as_deref().unwrap_or("").as_bytes();
    let name_len_actual = name_bytes.len() + 1; // include NUL
    let name_len_padded = name_len_actual.div_ceil(4) * 4;
    let name_pad = name_len_padded - name_len_actual;

    // Item sizes
    let mut total: usize = 4 + 4; // nl + name_len
    total += name_len_padded;
    for item in &label.items {
        let item_padded = (item.name.len() + 1).div_ceil(4) * 4;
        total += 4 + 4; // index + item_len
        total += item_padded;
    }

    writer.write_u32(byte_size(total, "label chunk")?)?;

    // Number of labels
    writer.write_i32(count(label.items.len(), "label item")?)?;

    // Padded name length + name data
    writer.write_i32(count(name_len_padded, "label name")?)?;
    writer.write_bytes(name_bytes)?;
    writer.write_u8(0)?;
    for _ in 0..name_pad {
        writer.write_u8(0)?;
    }

    // Items
    for item in &label.items {
        writer.write_i32(item.index)?;
        let item_bytes = item.name.as_bytes();
        let item_actual = item_bytes.len() + 1;
        let item_padded = item_actual.div_ceil(4) * 4;
        let item_pad = item_padded - item_actual;

        writer.write_i32(count(item_padded, "label item")?)?;
        writer.write_bytes(item_bytes)?;
        writer.write_u8(0)?;
        for _ in 0..item_pad {
            writer.write_u8(0)?;
        }
    }

    Ok(())
}

/// Number of clip planes to serialise, clamped to the format maximum.
fn clip_count(clips: &IclipPlanes) -> usize {
    usize::try_from(clips.count).unwrap_or(0).min(IMOD_CLIPSIZE)
}

/// Plane normal at `i`, falling back to the IMOD default when the vector is short.
fn clip_normal(clips: &IclipPlanes, i: usize) -> Ipoint {
    clips.normal.get(i).copied().unwrap_or(Ipoint {
        x: 0.0,
        y: 0.0,
        z: -1.0,
    })
}

/// Plane point at `i`, falling back to the origin when the vector is short.
fn clip_point(clips: &IclipPlanes, i: usize) -> Ipoint {
    clips.point.get(i).copied().unwrap_or_default()
}

/// Write the 4-byte clip header shared by `CLIP` and `MCLP`.
fn write_clip_header<W: WriteImod>(writer: &mut W, clips: &IclipPlanes) -> ImodResult<()> {
    writer.write_u8(clips.count.clamp(0, IMOD_CLIPSIZE as i32) as u8)?;
    writer.write_u8(u8::try_from(clips.flags).unwrap_or(u8::MAX))?;
    writer.write_u8(u8::try_from(clips.trans).unwrap_or(u8::MAX))?;
    writer.write_u8(u8::try_from(clips.plane).unwrap_or(u8::MAX))?;
    Ok(())
}

/// Write all normals followed by all points for `n` planes.
fn write_clip_plane_data<W: WriteImod>(
    writer: &mut W,
    clips: &IclipPlanes,
    n: usize,
) -> ImodResult<()> {
    for i in 0..n {
        let normal = clip_normal(clips, i);
        writer.write_f32(normal.x)?;
        writer.write_f32(normal.y)?;
        writer.write_f32(normal.z)?;
    }
    for i in 0..n {
        let point = clip_point(clips, i);
        writer.write_f32(point.x)?;
        writer.write_f32(point.y)?;
        writer.write_f32(point.z)?;
    }
    Ok(())
}

fn write_clip_planes<W: WriteImod>(writer: &mut W, clips: &IclipPlanes) -> ImodResult<()> {
    writer.write_u32(ID_CLIP)?;
    let n = clip_count(clips).max(1);
    writer.write_u32(SIZE_CLIP_HEADER + SIZE_CLIP_PLANE * n as u32)?;
    write_clip_header(writer, clips)?;
    write_clip_plane_data(writer, clips, n)?;
    Ok(())
}

fn write_view<W: WriteImod>(writer: &mut W, view: &Iview) -> ImodResult<()> {
    writer.write_u32(ID_VIEW)?;

    // Binary layout (see the IMOD binary specification):
    //   fovy, rad, aspect, cnear, cfar      (5 floats = 20)
    //   rot, trans, scale                   (9 floats = 36)  → cum 56
    //   mat[16]                             (64 bytes)       → cum 120
    //   world                               (4 bytes)        → cum 124
    //   label                               (VIEW_STRSIZE)   → cum 156
    //   dcstart, dcend, lightx, lighty, plax (5 floats = 20) → cum 176
    //   objvsize + bytesObjv                (8 bytes)        → cum 184
    //   objview data                        (variable)
    // View clip planes are stored separately as MCLP chunks.
    let objview_size = byte_size(view.objview.len(), "view object-view data")?;
    let chunk_size = VIEW_FIXED_SIZE
        .checked_add(8)
        .and_then(|size| size.checked_add(objview_size))
        .ok_or_else(|| ImodError::CorruptData("VIEW chunk size does not fit in u32".into()))?;
    writer.write_u32(chunk_size)?;

    // Section 1: fovy, rad, aspect, cnear, cfar, rot, trans, scale (14 floats)
    writer.write_f32(view.fovy)?;
    writer.write_f32(view.rad)?;
    writer.write_f32(view.aspect)?;
    writer.write_f32(view.cnear)?;
    writer.write_f32(view.cfar)?;
    writer.write_f32(view.rot.x)?;
    writer.write_f32(view.rot.y)?;
    writer.write_f32(view.rot.z)?;
    writer.write_f32(view.trans.x)?;
    writer.write_f32(view.trans.y)?;
    writer.write_f32(view.trans.z)?;
    writer.write_f32(view.scale.x)?;
    writer.write_f32(view.scale.y)?;
    writer.write_f32(view.scale.z)?;

    // Section 2: mat[16], world, label
    for &m in &view.mat {
        writer.write_f32(m)?;
    }
    writer.write_u32(view.world)?;
    writer.write_padded_string(&view.label, VIEW_STRSIZE)?;

    // Section 3: dcstart, dcend, lightx, lighty, plax (5 floats)
    writer.write_f32(view.dcstart)?;
    writer.write_f32(view.dcend)?;
    writer.write_f32(view.lightx)?;
    writer.write_f32(view.lighty)?;
    writer.write_f32(view.plax)?;

    // Section 4: objview header + raw data
    writer.write_i32(view.objvsize.max(0))?;
    writer.write_i32(count(view.objview.len(), "view object-view data")?)?;
    writer.write_bytes(&view.objview)?;

    Ok(())
}

fn write_view_clip<W: WriteImod>(writer: &mut W, clips: &IclipPlanes) -> ImodResult<()> {
    writer.write_u32(ID_MCLP)?;
    let n = clip_count(clips);
    writer.write_u32(SIZE_CLIP_HEADER + SIZE_CLIP_PLANE * n as u32)?;
    write_clip_header(writer, clips)?;
    write_clip_plane_data(writer, clips, n)?;
    Ok(())
}

fn write_slicer_angles<W: WriteImod>(writer: &mut W, slan: &SlicerAngles) -> ImodResult<()> {
    writer.write_u32(ID_SLAN)?;
    writer.write_u32(SIZE_SLAN)?;
    writer.write_i32(slan.time)?;
    writer.write_f32(slan.angles[0])?;
    writer.write_f32(slan.angles[1])?;
    writer.write_f32(slan.angles[2])?;
    writer.write_f32(slan.center.x)?;
    writer.write_f32(slan.center.y)?;
    writer.write_f32(slan.center.z)?;
    writer.write_padded_string(&slan.label, ANGLE_STRSIZE)?;
    Ok(())
}

fn write_store<W: WriteImod>(writer: &mut W, tag: u32, store: &Istore) -> ImodResult<()> {
    if store.items.is_empty() {
        return Ok(());
    }
    writer.write_u32(tag)?;
    writer.write_u32(byte_size(
        store.items.len() * SIZE_STORE_ITEM as usize,
        "store",
    )?)?;

    for item in &store.items {
        writer.write_u16(item.kind)?;
        writer.write_u16(item.flags)?;
        writer.write_i32(item.index)?;
        writer.write_u32(item.value_i as u32)?;
    }

    Ok(())
}
