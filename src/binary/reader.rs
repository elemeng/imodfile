//! Binary IMOD format reader.
//!
//! All integer and float values are stored in **big-endian** byte order
//! (per the IMOD binary specification).
//! The file is structured as a sequence of tagged chunks, each with a 4-byte
//! ID and a 4-byte data-size, followed by the chunk's payload.

use std::io::{Read, Seek, SeekFrom};

use crate::chunk_ids::*;
use crate::error::{ImodError, ImodResult};
use crate::model::*;

/// Upper bound on the bytes pre-allocated for a single read whose length comes
/// from the file.  Larger reads stream in chunks, so a corrupt length cannot
/// trigger a huge allocation before the data is actually present.
const MAX_PREALLOC: usize = 64 * 1024;

/// Chunk size used for streaming reads of file-declared lengths.
const READ_CHUNK: usize = 4096;

// ═════════════════════════════════════════════════════════════════════════════
//  Helper I/O traits
// ═════════════════════════════════════════════════════════════════════════════

trait ReadImod: Read + Seek {
    fn read_u32(&mut self) -> ImodResult<u32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(u32::from_be_bytes(buf))
    }

    fn read_i32(&mut self) -> ImodResult<i32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(i32::from_be_bytes(buf))
    }

    fn read_f32(&mut self) -> ImodResult<f32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(f32::from_be_bytes(buf))
    }

    fn read_u16(&mut self) -> ImodResult<u16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(u16::from_be_bytes(buf))
    }

    fn read_u8(&mut self) -> ImodResult<u8> {
        let mut buf = [0u8; 1];
        self.read_exact(&mut buf)?;
        Ok(buf[0])
    }

    fn read_i32s(&mut self, n: usize) -> ImodResult<Vec<i32>> {
        let mut v = Vec::with_capacity(n.min(MAX_PREALLOC / 4));
        let mut buf = [0u8; READ_CHUNK];
        let mut remaining = n;
        while remaining > 0 {
            let take = remaining.min(READ_CHUNK / 4);
            self.read_exact(&mut buf[..take * 4])?;
            for chunk in buf[..take * 4].chunks_exact(4) {
                v.push(i32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
            remaining -= take;
        }
        Ok(v)
    }

    fn read_f32s(&mut self, n: usize) -> ImodResult<Vec<f32>> {
        let mut v = Vec::with_capacity(n.min(MAX_PREALLOC / 4));
        let mut buf = [0u8; READ_CHUNK];
        let mut remaining = n;
        while remaining > 0 {
            let take = remaining.min(READ_CHUNK / 4);
            self.read_exact(&mut buf[..take * 4])?;
            for chunk in buf[..take * 4].chunks_exact(4) {
                v.push(f32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
            remaining -= take;
        }
        Ok(v)
    }

    fn read_bytes(&mut self, n: usize) -> ImodResult<Vec<u8>> {
        let mut v = Vec::with_capacity(n.min(MAX_PREALLOC));
        let mut buf = [0u8; READ_CHUNK];
        let mut remaining = n;
        while remaining > 0 {
            let take = remaining.min(READ_CHUNK);
            self.read_exact(&mut buf[..take])?;
            v.extend_from_slice(&buf[..take]);
            remaining -= take;
        }
        Ok(v)
    }

    fn read_padded_string(&mut self, len: usize) -> ImodResult<String> {
        let bytes = self.read_bytes(len)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        Ok(String::from_utf8_lossy(&bytes[..end]).to_string())
    }

    fn skip(&mut self, n: u32) -> ImodResult<()> {
        if n > 0 {
            self.seek(SeekFrom::Current(n as i64))?;
        }
        Ok(())
    }
}

impl<T: Read + Seek> ReadImod for T {}

// ═════════════════════════════════════════════════════════════════════════════
//  Validation helpers
// ═════════════════════════════════════════════════════════════════════════════

/// Convert a file-declared count to `usize`, rejecting negative values.
fn count(value: i32, what: &str) -> ImodResult<usize> {
    usize::try_from(value).map_err(|_| ImodError::CorruptData(format!("negative {what}: {value}")))
}

/// Multiply a file-declared count by a fixed stride without overflowing.
fn stride(n: usize, factor: usize, what: &str) -> ImodResult<usize> {
    n.checked_mul(factor)
        .ok_or_else(|| ImodError::CorruptData(format!("{what} count {n} is too large")))
}

/// Read `n` points stored as `3 * n` big-endian floats.
fn read_points<R: ReadImod>(reader: &mut R, n: usize, what: &str) -> ImodResult<Vec<Ipoint>> {
    let coords = reader.read_f32s(stride(n, 3, what)?)?;
    Ok(coords
        .chunks_exact(3)
        .map(|c| Ipoint {
            x: c[0],
            y: c[1],
            z: c[2],
        })
        .collect())
}

// ═════════════════════════════════════════════════════════════════════════════
//  Binary Reader
// ═════════════════════════════════════════════════════════════════════════════

/// Read an IMOD model from a binary reader.
///
/// The reader must support both [`Read`] and [`Seek`].  The binary format
/// uses big-endian byte order and a chunked structure starting with the
/// `IMOD` magic bytes.
///
/// For file-path convenience see [`Imod::load`].
///
/// # Errors
///
/// Returns [`ImodError::InvalidMagic`] if the data does not start with
/// `IMOD` magic bytes, [`ImodError::Io`] on read failures,
/// or [`ImodError::CorruptData`] if the chunk structure is malformed or the
/// data ends before the `IEOF` marker.
pub fn read_binary<R: Read + Seek>(reader: &mut R) -> ImodResult<Imod> {
    read_binary_inner(reader).map_err(|e| match e {
        // A file that stops mid-chunk is corrupt, not an I/O failure.
        ImodError::Io(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
            ImodError::CorruptData("unexpected end of file".into())
        }
        other => other,
    })
}

fn read_binary_inner<R: Read + Seek>(reader: &mut R) -> ImodResult<Imod> {
    let magic = reader.read_u32()?;
    if magic != ID_IMOD {
        return Err(ImodError::InvalidMagic);
    }

    let version = reader.read_u32()?;

    // Handle old V0.1 format
    if version == ID_V01 {
        return read_v01(reader);
    }

    // Version should be ID_VERSION_V12 = "V1.2" or a numeric version
    // For now we accept any non-zero value

    read_header_v02(reader, version)
}

fn read_v01<R: Read + Seek>(reader: &mut R) -> ImodResult<Imod> {
    let name = reader.read_padded_string(IMOD_STRSIZE)?;
    let header_ints = reader.read_i32s(9)?;
    let ofs = reader.read_f32s(3)?;

    let mut model = Imod {
        name,
        xmax: header_ints[0],
        ymax: header_ints[1],
        zmax: header_ints[2],
        objsize: header_ints[3],
        flags: header_ints[4] as u32,
        drawmode: header_ints[5],
        mousemode: header_ints[6],
        blacklevel: header_ints[7],
        whitelevel: header_ints[8],
        xoffset: ofs[0],
        yoffset: ofs[1],
        zoffset: ofs[2],
        ..Imod::default()
    };

    // V0.1: read n objects as V0.1 objects
    let objsize = count(model.objsize, "object count")?;
    for _ in 0..objsize {
        let obj = read_object_v01(reader)?;
        model.obj.push(obj);
    }

    Ok(model)
}

fn read_object_v01<R: ReadImod>(reader: &mut R) -> ImodResult<Iobj> {
    // Skip chunks until we find ID_OBJT
    loop {
        let id = reader.read_u32()?;
        if id == ID_OBJT {
            break;
        }
        let size = reader.read_u32()?;
        reader.skip(size)?;
    }

    let name = reader.read_padded_string(IMOD_STRSIZE)?;

    // extra layout: 0..3 = contsize, flags, axis, drawmode (rest zeroed)
    let extra_ints = reader.read_i32s(4)?;

    let colors = reader.read_f32s(3)?;

    let pdrawsize_raw = reader.read_i32()?;
    let pdrawsize = if pdrawsize_raw < 1 { 1 } else { pdrawsize_raw };

    let linewidth_raw = reader.read_i32()?;
    let linewidth = if linewidth_raw < 1 {
        1
    } else {
        linewidth_raw as u8
    };

    let trans = reader.read_i32()? as u8;
    let meshsize = reader.read_i32()?;

    let mut obj = Iobj {
        name,
        contsize: extra_ints[0],
        flags: extra_ints[1] as u32,
        axis: extra_ints[2],
        drawmode: extra_ints[3],
        red: colors[0],
        green: colors[1],
        blue: colors[2],
        pdrawsize,
        linewidth,
        linewidth2: 1,
        symbol: 0,
        symsize: 3,
        linesty: 0,
        symflags: 0,
        sympad: 0,
        trans,
        meshsize,
        ..Iobj::default()
    };

    // Read contours
    if obj.contsize > 0 {
        let contsize = count(obj.contsize, "contour count")?;
        for _ in 0..contsize {
            let cont = read_contour_v01(reader)?;
            obj.cont.push(cont);
        }
    }

    Ok(obj)
}

fn read_contour_v01<R: ReadImod>(reader: &mut R) -> ImodResult<Icont> {
    // Skip chunks until ID_CONT
    loop {
        let id = reader.read_u32()?;
        if id == ID_CONT {
            break;
        }
        let size = reader.read_u32()?;
        reader.skip(size)?;
    }

    let header = reader.read_i32s(4)?;
    let psize = header[0];
    // Other 3 ints are not used in V0.1

    let pnts_id = reader.read_u32()?;
    if pnts_id != ID_PNTS {
        return Err(ImodError::CorruptData(
            "expected ID_PNTS in V0.1 contour".into(),
        ));
    }

    let pts = read_points(
        reader,
        count(psize, "contour point count")?,
        "contour point",
    )?;

    Ok(Icont {
        psize,
        pts,
        ..Icont::default()
    })
}

/// Read a version >= V0.2 model (standard format).
fn read_header_v02<R: Read + Seek>(reader: &mut R, _version: u32) -> ImodResult<Imod> {
    let name = reader.read_padded_string(IMOD_STRSIZE)?;

    // 9 ints: xmax, ymax, zmax, objsize, flags, drawmode, mousemode, blacklevel, whitelevel
    let h9 = reader.read_i32s(9)?;

    // 6 floats: xoffset, yoffset, zoffset, xscale, yscale, zscale
    // C code writes as one block of 6, reads as 3+3
    let h6f = reader.read_f32s(6)?;

    // 5 ints: cindex.object, cindex.contour, cindex.point, ctime, tmax
    let h5 = reader.read_i32s(5)?;

    let pixsize = reader.read_f32()?;
    let units = reader.read_i32()?;
    let csum = reader.read_u32()?;

    let alpha_r = reader.read_f32s(3)?;

    let mut model = Imod {
        name,
        xmax: h9[0],
        ymax: h9[1],
        zmax: h9[2],
        objsize: h9[3],
        flags: h9[4] as u32,
        drawmode: h9[5],
        mousemode: h9[6],
        blacklevel: h9[7],
        whitelevel: h9[8],
        xoffset: h6f[0],
        yoffset: h6f[1],
        zoffset: h6f[2],
        xscale: h6f[3],
        yscale: h6f[4],
        zscale: h6f[5],
        cindex: Iindex {
            object: h5[0],
            contour: h5[1],
            point: h5[2],
        },
        ctime: h5[3],
        tmax: h5[4],
        pixsize,
        units,
        csum,
        alpha: alpha_r[0],
        beta: alpha_r[1],
        gamma: alpha_r[2],
        ..Imod::default()
    };

    // Objects are pushed as their chunks arrive; the header count is only used
    // to validate how many may appear.
    if model.objsize < 0 {
        return Err(ImodError::CorruptData(format!(
            "negative object count: {}",
            model.objsize
        )));
    }

    // Read chunks
    let mut obj_ind: i32 = -1;
    let mut cont_ind: i32 = -1;
    let mut mesh_ind: i32 = -1;
    let mut real_mesh_ind: i32 = -1;

    loop {
        let id = match reader.read_u32() {
            Ok(id) => id,
            Err(ImodError::Io(ref e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Err(ImodError::CorruptData(
                    "truncated file: missing IEOF marker".into(),
                ));
            }
            Err(e) => return Err(e),
        };

        match id {
            ID_OBJT => {
                obj_ind += 1;
                if obj_ind >= model.objsize {
                    return Err(ImodError::CorruptData(format!(
                        "object index {} out of range ({})",
                        obj_ind, model.objsize
                    )));
                }
                let obj = read_object(reader)?;
                model.obj.push(obj);
                cont_ind = -1;
                mesh_ind = -1;
                real_mesh_ind = -1;
            }

            ID_OLBL => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("OLBL without object".into()));
                }
                let label = read_label(reader)?;
                model.obj[obj_ind as usize].label = Some(label);
            }

            ID_CONT => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("CONT without object".into()));
                }
                cont_ind += 1;
                let obj = &mut model.obj[obj_ind as usize];
                if cont_ind >= obj.contsize {
                    return Err(ImodError::CorruptData(format!(
                        "contour index {} out of range ({})",
                        cont_ind, obj.contsize
                    )));
                }
                let cont = read_contour(reader)?;
                obj.cont.push(cont);
            }

            ID_LABL => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("LABL without object".into()));
                }
                let obj = &mut model.obj[obj_ind as usize];
                if cont_ind < 0 || cont_ind as usize >= obj.cont.len() {
                    return Err(ImodError::CorruptData("LABL without contour".into()));
                }
                let label = read_label(reader)?;
                obj.cont[cont_ind as usize].label = Some(label);
            }

            ID_SIZE => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("SIZE without object".into()));
                }
                let obj = &model.obj[obj_ind as usize];
                if cont_ind < 0 || cont_ind as usize >= obj.cont.len() {
                    return Err(ImodError::CorruptData("SIZE without contour".into()));
                }
                let psize = obj.cont[cont_ind as usize].psize;
                // The chunk declares how many sizes follow; consume exactly that.
                let size = reader.read_u32()?;
                let n = (size / 4) as usize;
                let sizes = reader.read_f32s(n)?;
                reader.skip(size % 4)?;
                if n != count(psize, "contour point count")? {
                    return Err(ImodError::CorruptData(format!(
                        "SIZE chunk holds {n} values but the contour declares {psize} points"
                    )));
                }
                let obj = &mut model.obj[obj_ind as usize];
                obj.cont[cont_ind as usize].sizes = if n == 0 { None } else { Some(sizes) };
            }

            ID_MESH => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("MESH without object".into()));
                }
                mesh_ind += 1;
                let obj = &mut model.obj[obj_ind as usize];
                let mesh = read_mesh(reader)?;
                // The object header counts only non-thickness meshes.
                if mesh.flag & IMOD_MESHFLAG_THICKNESS == 0 {
                    real_mesh_ind += 1;
                    if real_mesh_ind >= obj.meshsize {
                        return Err(ImodError::CorruptData(format!(
                            "mesh index {} out of range ({})",
                            real_mesh_ind, obj.meshsize
                        )));
                    }
                }
                obj.mesh.push(mesh);
            }

            ID_CLIP => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("CLIP without object".into()));
                }
                let clips = read_clip_planes(reader, model.flags)?;
                model.obj[obj_ind as usize].clips = clips;
            }

            ID_IMAT => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("IMAT without object".into()));
                }
                let size = reader.read_u32()?;
                let flags = model.flags;
                read_material(reader, &mut model.obj[obj_ind as usize], flags, size)?;
            }

            ID_VIEW => {
                read_view(reader, &mut model)?;
            }

            ID_MCLP => {
                read_view_clip(reader, &mut model)?;
            }

            ID_MINX => {
                let size = reader.read_u32()?;
                let ref_img = read_ref_image(reader, size)?;
                model.ref_image = Some(ref_img);
            }

            ID_MOST => {
                model.store = read_store(reader)?;
            }

            ID_OBST => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("OBST without object".into()));
                }
                model.obj[obj_ind as usize].store = read_store(reader)?;
            }

            ID_COST => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("COST without object".into()));
                }
                let obj = &model.obj[obj_ind as usize];
                if cont_ind < 0 || cont_ind as usize >= obj.cont.len() {
                    return Err(ImodError::CorruptData("COST without contour".into()));
                }
                let store = read_store(reader)?;
                let obj = &mut model.obj[obj_ind as usize];
                obj.cont[cont_ind as usize].store = store;
            }

            ID_MEST => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("MEST without object".into()));
                }
                let obj = &model.obj[obj_ind as usize];
                if mesh_ind < 0 || mesh_ind as usize >= obj.mesh.len() {
                    return Err(ImodError::CorruptData("MEST without mesh".into()));
                }
                let store = read_store(reader)?;
                let obj = &mut model.obj[obj_ind as usize];
                obj.mesh[mesh_ind as usize].store = store;
            }

            ID_MEPA => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("MEPA without object".into()));
                }
                let size = reader.read_u32()?;
                let mp = read_mesh_params(reader, size)?;
                model.obj[obj_ind as usize].mesh_param = Some(mp);
            }

            ID_SKLI => {
                if obj_ind < 0 || obj_ind as usize >= model.obj.len() {
                    return Err(ImodError::CorruptData("SKLI without object".into()));
                }
                let size = reader.read_u32()?;
                let skip_list = reader.read_f32s((size / 4) as usize)?;
                reader.skip(size % 4)?;
                if let Some(ref mut mp) = model.obj[obj_ind as usize].mesh_param {
                    mp.cap_skip_zlist = skip_list;
                }
            }

            ID_SLAN => {
                let size = reader.read_u32()?;
                let slan = read_slicer_angles(reader, size)?;
                model.slicer_angles.push(slan);
            }

            ID_OGRP => {
                // Skip object group data for now
                let size = reader.read_u32()?;
                reader.skip(size)?;
            }

            ID_IEOF => {
                break;
            }

            _ => {
                // Unknown chunk: read size and skip
                let size = reader.read_u32()?;
                reader.skip(size)?;
            }
        }
    }

    // Clamp current indices (matching C behavior)
    if model.objsize > 0 {
        if model.cindex.object >= model.objsize {
            model.cindex.object = model.objsize - 1;
        }
    } else {
        model.cindex.object = -1;
    }
    if model.cindex.object < 0 {
        model.cindex.contour = -1;
        model.cindex.point = -1;
    }

    Ok(model)
}

fn read_object<R: ReadImod>(reader: &mut R) -> ImodResult<Iobj> {
    let name = reader.read_padded_string(IOBJ_STRSIZE)?;

    // Read IOBJ_EXSIZE extra ints
    let extra = reader.read_i32s(IOBJ_EXSIZE)?;

    // Then contsize, flags, axis, drawmode
    let contsize = reader.read_i32()?;
    let flags = reader.read_u32()?;
    let axis = reader.read_i32()?;
    let drawmode = reader.read_i32()?;

    // Colors
    let red = reader.read_f32()?;
    let green = reader.read_f32()?;
    let blue = reader.read_f32()?;

    let pdrawsize = reader.read_i32()?;
    let symbol = reader.read_u8()?;
    let symsize_raw = reader.read_u8()?;
    let symsize = if symsize_raw == 0 { 3 } else { symsize_raw };
    let linewidth2_raw = reader.read_u8()?;
    let linewidth2 = if linewidth2_raw == 0 {
        1
    } else {
        linewidth2_raw
    };
    let linewidth = reader.read_u8()?;
    let linesty = reader.read_u8()?;
    let symflags = reader.read_u8()?;
    let sympad = reader.read_u8()?;
    let trans = reader.read_u8()?;

    // Mesh count (real meshes, not thickness) and surface count
    let meshsize = reader.read_i32()?;
    let surfsize = reader.read_i32()?;

    Ok(Iobj {
        name,
        extra,
        contsize,
        flags,
        axis,
        drawmode,
        red,
        green,
        blue,
        pdrawsize,
        symbol,
        symsize,
        linewidth2,
        linewidth,
        linesty,
        symflags,
        sympad,
        trans,
        meshsize,
        surfsize,
        ..Iobj::default()
    })
}

fn read_contour<R: ReadImod>(reader: &mut R) -> ImodResult<Icont> {
    let psize = reader.read_i32()?;
    let flags = reader.read_u32()?;
    let time = reader.read_i32()?;
    let surf = reader.read_i32()?;

    let mut cont = Icont {
        psize,
        flags,
        time,
        surf,
        ..Icont::default()
    };

    cont.pts = read_points(
        reader,
        count(psize, "contour point count")?,
        "contour point",
    )?;

    Ok(cont)
}

fn read_mesh<R: ReadImod>(reader: &mut R) -> ImodResult<Imesh> {
    let vsize = reader.read_i32()?;
    let lsize = reader.read_i32()?;
    let flag = reader.read_u32()?;
    let time = reader.read_u16()?;
    let surf = reader.read_u16()?;

    let mut mesh = Imesh {
        vsize,
        lsize,
        flag,
        time,
        surf,
        ..Imesh::default()
    };

    mesh.vert = read_points(reader, count(vsize, "mesh vertex count")?, "mesh vertex")?;
    mesh.list = reader.read_i32s(count(lsize, "mesh index count")?)?;

    Ok(mesh)
}

fn read_label<R: ReadImod>(reader: &mut R) -> ImodResult<Ilabel> {
    // The chunk declares its total size; strings inside are padded to 4 bytes.
    let chunk_size = reader.read_u32()?;
    let mut consumed: usize = 0;

    let nl = count(reader.read_i32()?, "label count")?;
    let name_len = count(reader.read_i32()?, "label name length")?;
    consumed += 8;

    let padded_name = pad4(name_len)?;
    let name_bytes = reader.read_bytes(padded_name)?;
    consumed = consumed
        .checked_add(padded_name)
        .ok_or_else(|| ImodError::CorruptData("label chunk size overflows".into()))?;
    let name = trimmed_string(&name_bytes);

    let mut items = Vec::new();
    for _ in 0..nl {
        let index = reader.read_i32()?;
        let item_len = count(reader.read_i32()?, "label item length")?;
        let padded_item = pad4(item_len)?;
        let bytes = reader.read_bytes(padded_item)?;
        consumed = consumed
            .checked_add(8 + padded_item)
            .ok_or_else(|| ImodError::CorruptData("label chunk size overflows".into()))?;
        items.push(IlabelItem {
            name: trimmed_string(&bytes).unwrap_or_default(),
            index,
        });
    }

    if chunk_size as usize > consumed {
        reader.skip((chunk_size as usize - consumed) as u32)?;
    }

    Ok(Ilabel { name, items })
}

/// Round a file-declared string length up to the 4-byte boundary used on disk.
fn pad4(len: usize) -> ImodResult<usize> {
    len.checked_add(3)
        .map(|n| n & !3)
        .ok_or_else(|| ImodError::CorruptData(format!("string length {len} is too large")))
}

/// Decode a NUL-terminated, 4-byte-padded string field.
fn trimmed_string(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    if end == 0 {
        None
    } else {
        Some(String::from_utf8_lossy(&bytes[..end]).to_string())
    }
}

/// Read a `CLIP` or `MCLP` payload: a 4-byte header followed by `n` planes.
///
/// The number of planes comes from the chunk size, not from `count`, which old
/// files store as 0 when a single turned-off plane was written.
fn read_clip_header<R: ReadImod>(
    reader: &mut R,
    size: i32,
    what: &str,
) -> ImodResult<(IclipPlanes, usize)> {
    if size < SIZE_CLIP_HEADER as i32 {
        return Err(ImodError::CorruptData(format!(
            "{what} chunk too small: {size} bytes"
        )));
    }

    let clips = IclipPlanes {
        count: reader.read_u8()? as i32,
        flags: reader.read_u8()? as u32,
        trans: reader.read_u8()? as u32,
        plane: reader.read_u8()? as u32,
        ..IclipPlanes::default()
    };

    let planes = (size - SIZE_CLIP_HEADER as i32) / SIZE_CLIP_PLANE as i32;
    if planes < 0 || planes as usize > IMOD_CLIPSIZE {
        return Err(ImodError::CorruptData(format!(
            "{what} chunk declares {planes} clip planes (max {IMOD_CLIPSIZE})"
        )));
    }

    Ok((clips, planes as usize))
}

/// Fill `clips` from `n` interleaved normal/point triplets.
fn read_clip_planes_into<R: ReadImod>(
    reader: &mut R,
    clips: &mut IclipPlanes,
    n: usize,
) -> ImodResult<()> {
    let norm_data = reader.read_f32s(n * 3)?;
    let pt_data = reader.read_f32s(n * 3)?;
    for (i, (norm, pt)) in norm_data
        .chunks_exact(3)
        .zip(pt_data.chunks_exact(3))
        .enumerate()
    {
        clips.normal[i] = Ipoint {
            x: norm[0],
            y: norm[1],
            z: norm[2],
        };
        clips.point[i] = Ipoint {
            x: pt[0],
            y: pt[1],
            z: pt[2],
        };
    }
    Ok(())
}

fn read_clip_planes<R: ReadImod>(reader: &mut R, flags: u32) -> ImodResult<IclipPlanes> {
    let size = reader.read_i32()?;
    let (mut clips, n) = read_clip_header(reader, size, "CLIP")?;
    read_clip_planes_into(reader, &mut clips, n)?;

    let consumed = SIZE_CLIP_HEADER as i32 + SIZE_CLIP_PLANE as i32 * n as i32;
    if size > consumed {
        reader.skip((size - consumed) as u32)?;
    }

    // Fix count for older files (matching C imodClipsFixCount)
    if clips.count == 0
        && (clips.point[0].x != 0.0
            || clips.point[0].y != 0.0
            || clips.point[0].z != 0.0
            || clips.normal[0].x != 0.0
            || clips.normal[0].y != 0.0
            || clips.normal[0].z != -1.0)
    {
        clips.flags &= 0xFE;
        clips.count = 1;
    } else if clips.count != 0 && (flags & IMODF_MULTIPLE_CLIP) == 0 {
        clips.flags |= 1;
        clips.count = 1;
    }

    Ok(clips)
}

fn read_material<R: ReadImod>(
    reader: &mut R,
    obj: &mut Iobj,
    flags: u32,
    size: u32,
) -> ImodResult<()> {
    if size < SIZE_IMAT {
        return Err(ImodError::CorruptData(format!(
            "IMAT chunk too small: {size} bytes"
        )));
    }

    if flags & IMODF_MAT1_IS_BYTES != 0 {
        // 4 bytes: ambient, diffuse, specular, shininess
        obj.ambient = reader.read_u8()?;
        obj.diffuse = reader.read_u8()?;
        obj.specular = reader.read_u8()?;
        obj.shininess = reader.read_u8()?;
        // 4 bytes: fillred, fillgreen, fillblue, quality
        obj.fillred = reader.read_u8()?;
        obj.fillgreen = reader.read_u8()?;
        obj.fillblue = reader.read_u8()?;
        obj.quality = reader.read_u8()?;
        // 4 bytes: mat2
        obj.mat2 = reader.read_i32()?;
        // 4 bytes: valblack, valwhite, matflags2 as byte, mesh_thickness
        obj.valblack = reader.read_u8()?;
        obj.valwhite = reader.read_u8()?;
        obj.matflags2 = reader.read_u8()? as i32;
        obj.mesh_thickness = reader.read_u8()?;
    } else {
        // Older format: ambient+diffuse+specular+shininess (1 byte each), then 3 ints
        obj.ambient = reader.read_u8()?;
        obj.diffuse = reader.read_u8()?;
        obj.specular = reader.read_u8()?;
        obj.shininess = reader.read_u8()?;
        let fillred = reader.read_i32()?;
        obj.fillred = fillred as u8;
        let fillgreen = reader.read_i32()?;
        obj.fillgreen = fillgreen as u8;
        let fillblue = reader.read_i32()?;
        obj.fillblue = fillblue as u8;
    }

    reader.skip(size - SIZE_IMAT)?;

    if (flags & IMODF_HAS_MESH_THICK) == 0 {
        obj.mesh_thickness = 0;
    }

    Ok(())
}

fn read_mesh_params<R: ReadImod>(reader: &mut R, size: u32) -> ImodResult<ImeshParams> {
    if size < SIZE_MEPA {
        return Err(ImodError::CorruptData(format!(
            "MEPA chunk too small: {size} bytes"
        )));
    }
    let mut mp = ImeshParams::default();
    let flags = reader.read_i32s(9)?;
    mp.flags.copy_from_slice(&flags);
    let overlap = reader.read_f32s(10)?;
    mp.overlap.copy_from_slice(&overlap);
    reader.skip(size - SIZE_MEPA)?;
    Ok(mp)
}

fn read_slicer_angles<R: ReadImod>(reader: &mut R, size: u32) -> ImodResult<SlicerAngles> {
    if size < SIZE_SLAN {
        return Err(ImodError::CorruptData(format!(
            "SLAN chunk too small: {size} bytes"
        )));
    }
    let time = reader.read_i32()?;
    let floats = reader.read_f32s(6)?;
    let mut slan = SlicerAngles {
        time,
        angles: [floats[0], floats[1], floats[2]],
        ..SlicerAngles::default()
    };
    slan.center = Ipoint {
        x: floats[3],
        y: floats[4],
        z: floats[5],
    };
    slan.label = reader.read_padded_string(ANGLE_STRSIZE)?;
    reader.skip(size - SIZE_SLAN)?;
    Ok(slan)
}

/// Read a `VIEW` chunk.  A 4-byte chunk only carries the current-view index
/// (`cview`); anything larger holds a full view record.
fn read_view<R: ReadImod>(reader: &mut R, model: &mut Imod) -> ImodResult<()> {
    let lbuf = reader.read_i32()?;
    if lbuf < 0 {
        return Err(ImodError::CorruptData(format!(
            "negative VIEW chunk size: {lbuf}"
        )));
    }

    // Only cview stored (4-byte chunk)
    if lbuf == 4 {
        model.cview = reader.read_i32()?;
        return Ok(());
    }

    let mut view = Iview::default();
    let mut consumed: i32 = 0;

    // The C code writes 30 floats (fovy through mat[]), then world + label,
    // then 5 floats (dcstart..plax), then optional objview data.  Each section
    // is only read when the chunk actually holds it.

    // Section 1: core fields (fovy, rad, aspect, cnear, cfar, rot, trans, scale) — 14 floats
    if lbuf - consumed >= 56 {
        let core = reader.read_f32s(14)?;
        view.fovy = core[0];
        view.rad = core[1];
        view.aspect = core[2];
        view.cnear = core[3];
        view.cfar = core[4];
        view.rot = Ipoint {
            x: core[5],
            y: core[6],
            z: core[7],
        };
        view.trans = Ipoint {
            x: core[8],
            y: core[9],
            z: core[10],
        };
        view.scale = Ipoint {
            x: core[11],
            y: core[12],
            z: core[13],
        };
        consumed += 56;
    }

    // Section 2: mat[16] (64), world (4), label (VIEW_STRSIZE)
    let section2 = 64 + 4 + VIEW_STRSIZE as i32;
    if lbuf - consumed >= section2 {
        let mat = reader.read_f32s(16)?;
        view.mat.copy_from_slice(&mat);
        view.world = reader.read_u32()?;
        view.label = reader.read_padded_string(VIEW_STRSIZE)?;
        consumed += section2;
    }

    // Section 3: dcstart, dcend, lightx, lighty, plax — 5 floats
    if lbuf - consumed >= 20 {
        let extras = reader.read_f32s(5)?;
        view.dcstart = extras[0];
        view.dcend = extras[1];
        view.lightx = extras[2];
        view.lighty = extras[3];
        view.plax = extras[4];
        consumed += 20;
    }

    // Section 4: object view data, kept as raw bytes
    if lbuf - consumed >= 8 {
        let objvsize = reader.read_i32()?;
        let bytes_objv = reader.read_i32()?;
        consumed += 8;
        if objvsize < 0 || bytes_objv < 0 {
            return Err(ImodError::CorruptData(format!(
                "invalid VIEW object-view header: objvsize={objvsize}, bytes={bytes_objv}"
            )));
        }
        if bytes_objv > lbuf - consumed {
            return Err(ImodError::CorruptData(format!(
                "VIEW object-view data ({bytes_objv} bytes) exceeds the chunk"
            )));
        }
        view.objvsize = objvsize;
        view.objview = reader.read_bytes(bytes_objv as usize)?;
        consumed += bytes_objv;
    }

    // Skip any remaining unread data in the chunk
    if lbuf > consumed {
        reader.skip((lbuf - consumed) as u32)?;
    }

    model.view.push(view);
    model.viewsize = model.view.len() as i32;

    Ok(())
}

fn read_view_clip<R: ReadImod>(reader: &mut R, model: &mut Imod) -> ImodResult<()> {
    let size = reader.read_i32()?;
    let (mut clips, n) = read_clip_header(reader, size, "MCLP")?;

    // Always consume the planes so the chunk stays aligned even when there is
    // no view to attach them to.
    read_clip_planes_into(reader, &mut clips, n)?;

    if let Some(view) = model.view.last_mut() {
        view.clips = clips;
    }

    let consumed = SIZE_CLIP_HEADER as i32 + SIZE_CLIP_PLANE as i32 * n as i32;
    if size > consumed {
        reader.skip((size - consumed) as u32)?;
    }

    Ok(())
}

fn read_ref_image<R: ReadImod>(reader: &mut R, size: u32) -> ImodResult<IrefImage> {
    if size < SIZE_MINX {
        return Err(ImodError::CorruptData(format!(
            "MINX chunk too small: {size} bytes"
        )));
    }
    let values = reader.read_f32s(18)?;
    reader.skip(size - SIZE_MINX)?;
    let point = |i: usize| Ipoint {
        x: values[i],
        y: values[i + 1],
        z: values[i + 2],
    };
    Ok(IrefImage {
        oscale: point(0),
        otrans: point(3),
        orot: point(6),
        cscale: point(9),
        ctrans: point(12),
        crot: point(15),
    })
}

fn read_store<R: ReadImod>(reader: &mut R) -> ImodResult<Istore> {
    // Store chunks hold a bare sequence of 12-byte records: the record count
    // comes from the chunk size, there is no leading count field.
    let size = reader.read_u32()?;
    let n_items = (size / SIZE_STORE_ITEM) as usize;
    reader.skip(size % SIZE_STORE_ITEM)?;

    let mut store = Istore::default();
    for _ in 0..n_items {
        let kind = reader.read_u16()?;
        let flags = reader.read_u16()?;
        let index = reader.read_i32()?;
        let bits = reader.read_u32()?;
        store.items.push(IstoreItem {
            kind,
            flags,
            index,
            value_i: bits as i32,
            value_f: f32::from_bits(bits),
        });
    }

    Ok(store)
}
