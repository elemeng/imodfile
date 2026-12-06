//! ASCII IMOD format reader and writer.
//!
//! The ASCII format uses line-oriented text.  Lines starting with `#` are
//! comments and blank lines are ignored.  The first significant line must be
//! `imod N`.  Property lines set model-level and object-level values; `object`,
//! `contour` and `mesh` lines start data blocks whose element counts are given
//! on the header line.
//!
//! ## Fields the ASCII format cannot carry
//!
//! The format has no encoding for stored views, slicer angles, general storage
//! (`Istore`), labels, clipping planes, meshing parameters, `Iobj::extra`, or
//! `Imod::csum`.  [`write_ascii`] silently drops them and [`read_ascii`] never
//! produces them, so an ASCII round-trip loses that data.  Use the binary
//! format when it matters.

use std::io::{BufRead, BufReader, Read, Write};
use std::str::FromStr;

use crate::error::{ImodError, ImodResult};
use crate::model::*;

// ═════════════════════════════════════════════════════════════════════════════
//  Parsing helpers
// ═════════════════════════════════════════════════════════════════════════════

/// Sequential reader over the significant (non-blank, non-comment) lines.
struct Lines<'a, R: Read> {
    inner: std::io::Lines<BufReader<&'a mut R>>,
    line_no: usize,
}

impl<'a, R: Read> Lines<'a, R> {
    fn new(reader: &'a mut R) -> Self {
        Lines {
            inner: BufReader::new(reader).lines(),
            line_no: 0,
        }
    }

    /// Next significant line with its 1-based line number, or `None` at EOF.
    fn next(&mut self) -> ImodResult<Option<(usize, String)>> {
        for line in self.inner.by_ref() {
            let line = line?;
            self.line_no += 1;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            return Ok(Some((self.line_no, trimmed.to_string())));
        }
        Ok(None)
    }
}

fn corrupt<T>(line: usize, message: impl std::fmt::Display) -> ImodResult<T> {
    Err(ImodError::CorruptData(format!("line {line}: {message}")))
}

fn parse<T: FromStr>(text: &str, line: usize, what: &str) -> ImodResult<T> {
    text.parse::<T>()
        .map_err(|_| ImodError::CorruptData(format!("line {line}: invalid {what}: {text:?}")))
}

fn field<'a>(parts: &'a [&'a str], index: usize, line: usize, what: &str) -> ImodResult<&'a str> {
    match parts.get(index) {
        Some(value) => Ok(value),
        None => corrupt(line, format!("missing {what}")),
    }
}

/// Parse the first three whitespace-separated numbers on a line.
fn parse_triple<T: FromStr>(parts: &[&str], line: usize, what: &str) -> ImodResult<[T; 3]> {
    let mut values = Vec::with_capacity(3);
    for value in parts.iter().take(3) {
        values.push(parse::<T>(value, line, what)?);
    }
    let found = values.len();
    <[T; 3]>::try_from(values).map_err(|_| {
        ImodError::CorruptData(format!("line {line}: {what} needs 3 values, found {found}"))
    })
}

fn units_to_str(units: i32) -> &'static str {
    match units {
        3 => "km",
        1 => "m",
        -2 => "cm",
        -3 => "mm",
        -6 => "um",
        -9 => "nm",
        -10 => "A",
        -12 => "pm",
        _ => "",
    }
}

fn str_to_units(text: &str, line: usize) -> ImodResult<i32> {
    match text {
        "" | "pixels" => Ok(0),
        "km" => Ok(3),
        "m" => Ok(1),
        "cm" => Ok(-2),
        "mm" => Ok(-3),
        "um" | "micron" | "microns" => Ok(-6),
        "nm" => Ok(-9),
        "A" | "angstrom" | "angstroms" => Ok(-10),
        "pm" => Ok(-12),
        other => corrupt(line, format!("unknown units: {other:?}")),
    }
}

// ═════════════════════════════════════════════════════════════════════════════
//  ASCII Reader
// ═════════════════════════════════════════════════════════════════════════════

/// Read an IMOD model from ASCII format.
///
/// The input is a line-oriented text format where lines starting with `#` are
/// comments.  The first significant line must be `imod` followed by the number
/// of objects.
///
/// Object, contour and mesh indices must appear in ascending order starting at
/// zero; gaps are rejected rather than padded with empty entries.
///
/// For file-path convenience see [`Imod::load`].
///
/// # Errors
///
/// Returns [`ImodError::CorruptData`] — including the offending line number —
/// if the file does not follow the expected structure, or [`ImodError::Io`] on
/// read failures.
pub fn read_ascii<R: Read>(reader: &mut R) -> ImodResult<Imod> {
    let mut lines = Lines::new(reader);
    let mut model = Imod::default();

    let (line_no, first) = match lines.next()? {
        Some(found) => found,
        None => return Err(ImodError::CorruptData("empty file".into())),
    };
    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.first() != Some(&"imod") {
        return corrupt(line_no, format!("expected 'imod N', got {first:?}"));
    }
    if let Some(declared) = parts.get(1) {
        let _: i32 = parse(declared, line_no, "object count")?;
    }

    let mut current_obj: Option<usize> = None;
    let mut current_cont: Option<usize> = None;
    let mut current_mesh: Option<usize> = None;

    while let Some((line_no, line)) = lines.next()? {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let Some((keyword, _)) = parts.split_first() else {
            continue;
        };
        match *keyword {
            "object" => {
                let ob = parse::<usize>(
                    field(&parts, 1, line_no, "object index")?,
                    line_no,
                    "object index",
                )?;
                let _: i32 = parse(
                    field(&parts, 2, line_no, "contour count")?,
                    line_no,
                    "contour count",
                )?;
                let _: i32 = parse(
                    field(&parts, 3, line_no, "mesh count")?,
                    line_no,
                    "mesh count",
                )?;
                if ob != model.obj.len() {
                    return corrupt(
                        line_no,
                        format!(
                            "object index {ob} is out of order (expected {})",
                            model.obj.len()
                        ),
                    );
                }
                model.obj.push(Iobj::default());
                current_obj = Some(ob);
                current_cont = None;
                current_mesh = None;
            }

            "contour" => {
                let oi = match current_obj {
                    Some(oi) => oi,
                    None => return corrupt(line_no, "contour outside of an object"),
                };
                let co = parse::<usize>(
                    field(&parts, 1, line_no, "contour index")?,
                    line_no,
                    "contour index",
                )?;
                let surf = parse::<i32>(
                    field(&parts, 2, line_no, "surface number")?,
                    line_no,
                    "surface number",
                )?;
                let npts = parse::<usize>(
                    field(&parts, 3, line_no, "point count")?,
                    line_no,
                    "point count",
                )?;
                let Some(obj) = model.obj.get_mut(oi) else {
                    return corrupt(line_no, "contour outside of an object");
                };
                let cont_len = obj.cont.len();
                if co != cont_len {
                    return corrupt(
                        line_no,
                        format!("contour index {co} is out of order (expected {cont_len})"),
                    );
                }

                let mut cont = Icont {
                    surf,
                    ..Icont::default()
                };
                // Sizes grow with the points actually read, so the declared
                // point count cannot drive an allocation on its own.
                let mut sizes: Vec<f32> = Vec::new();
                let mut has_sizes = false;
                for _ in 0..npts {
                    let (pt_line_no, pt_line) = match lines.next()? {
                        Some(found) => found,
                        None => {
                            return corrupt(
                                line_no,
                                format!(
                                    "contour {co} declares {npts} points but the file ends early"
                                ),
                            );
                        }
                    };
                    let pt_parts: Vec<&str> = pt_line.split_whitespace().collect();
                    let [x, y, z] = parse_triple::<f32>(&pt_parts, pt_line_no, "point coordinate")?;
                    cont.pts.push(Ipoint { x, y, z });
                    let size = match pt_parts.get(3) {
                        Some(text) => {
                            has_sizes = true;
                            parse::<f32>(text, pt_line_no, "point size")?
                        }
                        None => -1.0,
                    };
                    sizes.push(size);
                }
                cont.psize = cont.pts.len() as i32;
                cont.sizes = has_sizes.then_some(sizes);

                obj.cont.push(cont);
                current_cont = Some(co);
                current_mesh = None;
            }

            "mesh" => {
                let oi = match current_obj {
                    Some(oi) => oi,
                    None => return corrupt(line_no, "mesh outside of an object"),
                };
                let mh = parse::<usize>(
                    field(&parts, 1, line_no, "mesh index")?,
                    line_no,
                    "mesh index",
                )?;
                let vsize = parse::<usize>(
                    field(&parts, 2, line_no, "vertex count")?,
                    line_no,
                    "vertex count",
                )?;
                let lsize = parse::<usize>(
                    field(&parts, 3, line_no, "index count")?,
                    line_no,
                    "index count",
                )?;
                let Some(obj) = model.obj.get_mut(oi) else {
                    return corrupt(line_no, "mesh outside of an object");
                };
                let mesh_len = obj.mesh.len();
                if mh != mesh_len {
                    return corrupt(
                        line_no,
                        format!("mesh index {mh} is out of order (expected {mesh_len})"),
                    );
                }

                let mut mesh = Imesh::default();
                for _ in 0..vsize {
                    let (v_line_no, v_line) = match lines.next()? {
                        Some(found) => found,
                        None => {
                            return corrupt(
                                line_no,
                                format!(
                                    "mesh {mh} declares {vsize} vertices but the file ends early"
                                ),
                            );
                        }
                    };
                    let v_parts: Vec<&str> = v_line.split_whitespace().collect();
                    let [x, y, z] = parse_triple::<f32>(&v_parts, v_line_no, "vertex coordinate")?;
                    mesh.vert.push(Ipoint { x, y, z });
                }
                for _ in 0..lsize {
                    let (i_line_no, i_line) = match lines.next()? {
                        Some(found) => found,
                        None => {
                            return corrupt(
                                line_no,
                                format!(
                                    "mesh {mh} declares {lsize} indices but the file ends early"
                                ),
                            );
                        }
                    };
                    mesh.list
                        .push(parse::<i32>(i_line.trim(), i_line_no, "mesh index")?);
                }
                mesh.vsize = mesh.vert.len() as i32;
                mesh.lsize = mesh.list.len() as i32;

                obj.mesh.push(mesh);
                current_mesh = Some(mh);
                current_cont = None;
            }

            _ => {
                if let Some(oi) = current_obj {
                    let Some(obj) = model.obj.get_mut(oi) else {
                        return corrupt(line_no, "property outside of an object");
                    };
                    parse_object_property(obj, &line, &parts, line_no, current_cont, current_mesh)?;
                } else {
                    parse_model_property(&mut model, &line, &parts, line_no)?;
                }
            }
        }
    }

    for obj in &mut model.obj {
        obj.contsize = obj.cont.len() as i32;
        obj.meshsize = obj.mesh.len() as i32;
    }
    model.objsize = model.obj.len() as i32;

    Ok(model)
}

fn parse_model_property(
    model: &mut Imod,
    line: &str,
    parts: &[&str],
    line_no: usize,
) -> ImodResult<()> {
    let Some((keyword, rest)) = parts.split_first() else {
        return corrupt(line_no, "empty property line");
    };
    match *keyword {
        "name" => {
            model.name = line.strip_prefix("name").unwrap_or("").trim().to_string();
        }
        "max" => {
            let [xmax, ymax, zmax] = parse_triple::<i32>(rest, line_no, "max")?;
            model.xmax = xmax;
            model.ymax = ymax;
            model.zmax = zmax;
        }
        "offsets" => {
            let [xoffset, yoffset, zoffset] = parse_triple::<f32>(rest, line_no, "offsets")?;
            model.xoffset = xoffset;
            model.yoffset = yoffset;
            model.zoffset = zoffset;
        }
        "angles" => {
            let [alpha, beta, gamma] = parse_triple::<f32>(rest, line_no, "angles")?;
            model.alpha = alpha;
            model.beta = beta;
            model.gamma = gamma;
        }
        "scale" => {
            let [xscale, yscale, zscale] = parse_triple::<f32>(rest, line_no, "scale")?;
            model.xscale = xscale;
            model.yscale = yscale;
            model.zscale = zscale;
        }
        "mousemode" => {
            model.mousemode = parse(field(parts, 1, line_no, "mousemode")?, line_no, "mousemode")?;
        }
        "drawmode" => {
            model.drawmode = parse(field(parts, 1, line_no, "drawmode")?, line_no, "drawmode")?;
        }
        "b&w_level" => {
            let rest = line.strip_prefix("b&w_level").unwrap_or("").trim();
            let (black, white) = match rest.split_once(',') {
                Some(pair) => pair,
                None => return corrupt(line_no, format!("expected 'black,white', got {rest:?}")),
            };
            model.blacklevel = parse(black.trim(), line_no, "black level")?;
            model.whitelevel = parse(white.trim(), line_no, "white level")?;
        }
        // Recognised for compatibility but not represented in the data model.
        "resolution" | "threshold" => {
            let _: i32 = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?;
        }
        "pixsize" => {
            model.pixsize = parse(field(parts, 1, line_no, "pixsize")?, line_no, "pixsize")?;
        }
        "units" => {
            let text = parts.get(1).copied().unwrap_or("");
            model.units = str_to_units(text, line_no)?;
        }
        "flipped" => {
            let flipped = parse::<i32>(field(parts, 1, line_no, "flipped")?, line_no, "flipped")?;
            if flipped != 0 {
                model.flags |= IMODF_FLIPYZ;
            } else {
                model.flags &= !IMODF_FLIPYZ;
            }
        }
        "modelflags" => {
            model.flags = parse(
                field(parts, 1, line_no, "modelflags")?,
                line_no,
                "modelflags",
            )?;
        }
        "currentview" => {
            model.cview = parse(
                field(parts, 1, line_no, "currentview")?,
                line_no,
                "currentview",
            )?;
        }
        "cindex" => {
            let [object, contour, point] = parse_triple::<i32>(rest, line_no, "cindex")?;
            model.cindex = Iindex {
                object,
                contour,
                point,
            };
        }
        "ctime" => {
            model.ctime = parse(field(parts, 1, line_no, "ctime")?, line_no, "ctime")?;
        }
        "tmax" => {
            model.tmax = parse(field(parts, 1, line_no, "tmax")?, line_no, "tmax")?;
        }
        "refcurscale" | "refcurtrans" | "refcurrot" | "refoldscale" | "refoldtrans"
        | "refoldrot" => {
            let [x, y, z] = parse_triple::<f32>(rest, line_no, keyword)?;
            let point = Ipoint { x, y, z };
            let ref_img = model.ref_image.get_or_insert_with(IrefImage::default);
            match *keyword {
                "refcurscale" => ref_img.cscale = point,
                "refcurtrans" => ref_img.ctrans = point,
                "refcurrot" => ref_img.crot = point,
                "refoldscale" => ref_img.oscale = point,
                "refoldtrans" => ref_img.otrans = point,
                _ => ref_img.orot = point,
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_object_property(
    obj: &mut Iobj,
    line: &str,
    parts: &[&str],
    line_no: usize,
    cont_idx: Option<usize>,
    mesh_idx: Option<usize>,
) -> ImodResult<()> {
    let Some((keyword, rest)) = parts.split_first() else {
        return corrupt(line_no, "empty property line");
    };
    match *keyword {
        "name" => {
            obj.name = line.strip_prefix("name").unwrap_or("").trim().to_string();
        }
        "color" => {
            let [red, green, blue] = parse_triple::<f32>(rest, line_no, "color")?;
            obj.red = red;
            obj.green = green;
            obj.blue = blue;
            obj.trans = parse(
                field(parts, 4, line_no, "transparency")?,
                line_no,
                "transparency",
            )?;
        }
        "Fillcolor" => {
            let [fillred, fillgreen, fillblue] = parse_triple::<u8>(rest, line_no, "fill colour")?;
            obj.fillred = fillred;
            obj.fillgreen = fillgreen;
            obj.fillblue = fillblue;
        }
        "open" => obj.flags |= IMOD_OBJFLAG_OPEN,
        "closed" => obj.flags &= !IMOD_OBJFLAG_OPEN,
        "fill" => obj.flags |= IMOD_OBJFLAG_FILL,
        "scattered" => obj.flags |= IMOD_OBJFLAG_SCAT,
        "insideout" => obj.flags |= IMOD_OBJFLAG_OUT,
        "drawmesh" => obj.flags |= IMOD_OBJFLAG_MESH,
        "nolines" => obj.flags |= IMOD_OBJFLAG_NOLINE,
        "bothsides" => obj.flags |= IMOD_OBJFLAG_TWO_SIDE,
        "usefill" => obj.flags |= IMOD_OBJFLAG_FCOLOR,
        "pntusefill" => obj.flags |= IMOD_OBJFLAG_FCOLOR_PNT,
        "pntonsec" => obj.flags |= IMOD_OBJFLAG_PNT_ON_SEC,
        "antialias" => obj.flags |= IMOD_OBJFLAG_ANTI_ALIAS,
        "hastimes" => obj.flags |= IMOD_OBJFLAG_TIME,
        "usevalue" => obj.flags |= IMOD_OBJFLAG_USE_VALUE,
        "valcolor" => obj.flags |= IMOD_OBJFLAG_MCOLOR,
        "nodraw" => obj.flags |= IMOD_OBJFLAG_OFF,
        "drawlabel" => obj.flags |= IMOD_OBJFLAG_DRAW_LABEL,
        "scalewidth" => obj.flags |= IMOD_OBJFLAG_SCALE_WDTH,
        "linewidth" => obj.linewidth = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "width2D" => obj.linewidth2 = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "symbol" => obj.symbol = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "symsize" => obj.symsize = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "symflags" => obj.symflags = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "ambient" => obj.ambient = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "diffuse" => obj.diffuse = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "specular" => obj.specular = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "shininess" => obj.shininess = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "obquality" => obj.quality = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "valblack" => obj.valblack = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "valwhite" => obj.valwhite = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "meshthick" => {
            obj.mesh_thickness = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?
        }
        "surfsize" => obj.surfsize = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "pointsize" => obj.pdrawsize = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "axis" => obj.axis = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "drawmode" => obj.drawmode = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "matflags2" => obj.matflags2 = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "mat2" => obj.mat2 = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?,
        "contflags" => {
            let idx = match cont_idx {
                Some(idx) => idx,
                None => return corrupt(line_no, "contflags outside of a contour"),
            };
            let Some(cont) = obj.cont.get_mut(idx) else {
                return corrupt(line_no, "contflags outside of a contour");
            };
            cont.flags = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?;
        }
        "conttime" => {
            let idx = match cont_idx {
                Some(idx) => idx,
                None => return corrupt(line_no, "conttime outside of a contour"),
            };
            let Some(cont) = obj.cont.get_mut(idx) else {
                return corrupt(line_no, "conttime outside of a contour");
            };
            cont.time = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?;
        }
        "Meshflags" => {
            let idx = match mesh_idx {
                Some(idx) => idx,
                None => return corrupt(line_no, "Meshflags outside of a mesh"),
            };
            let Some(mesh) = obj.mesh.get_mut(idx) else {
                return corrupt(line_no, "Meshflags outside of a mesh");
            };
            mesh.flag = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?;
        }
        "Meshtime" => {
            let idx = match mesh_idx {
                Some(idx) => idx,
                None => return corrupt(line_no, "Meshtime outside of a mesh"),
            };
            let Some(mesh) = obj.mesh.get_mut(idx) else {
                return corrupt(line_no, "Meshtime outside of a mesh");
            };
            mesh.time = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?;
        }
        "Meshsurf" => {
            let idx = match mesh_idx {
                Some(idx) => idx,
                None => return corrupt(line_no, "Meshsurf outside of a mesh"),
            };
            let Some(mesh) = obj.mesh.get_mut(idx) else {
                return corrupt(line_no, "Meshsurf outside of a mesh");
            };
            mesh.surf = parse(field(parts, 1, line_no, keyword)?, line_no, keyword)?;
        }
        _ => {}
    }
    Ok(())
}

// ═════════════════════════════════════════════════════════════════════════════
//  ASCII Writer
// ═════════════════════════════════════════════════════════════════════════════

/// Write an IMOD model to ASCII format.
///
/// Produces a human-readable line-oriented text file with `#` comments,
/// object headers, contour point lists, and mesh data.  Every count written is
/// derived from the corresponding vector, so the file stays self-consistent
/// even when the cached `*size` fields are stale.
///
/// Stored views, slicer angles, general storage, labels, clipping planes,
/// meshing parameters, `Iobj::extra` and `Imod::csum` have no ASCII encoding
/// and are dropped.
///
/// For file-path convenience see [`Imod::save`] (ASCII is selected when the
/// path ends with `.txt` or `.ascii`).
///
/// # Errors
///
/// Returns [`ImodError::Io`] if the write fails.
pub fn write_ascii<W: Write>(writer: &mut W, model: &Imod) -> ImodResult<()> {
    writeln!(writer, "# imod ascii file version 2.0")?;
    writeln!(writer)?;
    writeln!(writer, "imod {}", model.obj.len())?;
    writeln!(writer, "name {}", model.name)?;
    writeln!(writer, "max {} {} {}", model.xmax, model.ymax, model.zmax)?;
    writeln!(
        writer,
        "offsets {} {} {}",
        model.xoffset, model.yoffset, model.zoffset
    )?;
    writeln!(
        writer,
        "angles {} {} {}",
        model.alpha, model.beta, model.gamma
    )?;
    writeln!(
        writer,
        "scale {} {} {}",
        model.xscale, model.yscale, model.zscale
    )?;
    writeln!(writer, "mousemode {}", model.mousemode)?;
    writeln!(writer, "drawmode {}", model.drawmode)?;
    writeln!(
        writer,
        "b&w_level {},{}",
        model.blacklevel, model.whitelevel
    )?;
    writeln!(writer, "pixsize {}", model.pixsize)?;
    writeln!(writer, "units {}", units_to_str(model.units))?;
    writeln!(
        writer,
        "flipped {}",
        i32::from(model.flags & IMODF_FLIPYZ != 0)
    )?;
    writeln!(writer, "modelflags {}", model.flags)?;
    writeln!(writer, "currentview {}", model.cview)?;
    writeln!(
        writer,
        "cindex {} {} {}",
        model.cindex.object, model.cindex.contour, model.cindex.point
    )?;
    writeln!(writer, "ctime {}", model.ctime)?;
    writeln!(writer, "tmax {}", model.tmax)?;

    if let Some(ref ref_img) = model.ref_image {
        for (keyword, point) in [
            ("refoldscale", ref_img.oscale),
            ("refoldtrans", ref_img.otrans),
            ("refoldrot", ref_img.orot),
            ("refcurscale", ref_img.cscale),
            ("refcurtrans", ref_img.ctrans),
            ("refcurrot", ref_img.crot),
        ] {
            writeln!(writer, "{keyword} {} {} {}", point.x, point.y, point.z)?;
        }
    }

    for (ob_idx, obj) in model.obj.iter().enumerate() {
        writeln!(writer)?;
        writeln!(
            writer,
            "object {} {} {}",
            ob_idx,
            obj.cont.len(),
            obj.mesh.len()
        )?;
        writeln!(writer, "name {}", obj.name)?;
        writeln!(
            writer,
            "color {} {} {} {}",
            obj.red, obj.green, obj.blue, obj.trans
        )?;

        if obj.fillred != 0 || obj.fillgreen != 0 || obj.fillblue != 0 {
            writeln!(
                writer,
                "Fillcolor {} {} {}",
                obj.fillred, obj.fillgreen, obj.fillblue
            )?;
        }

        for (flag, keyword) in [
            (IMOD_OBJFLAG_OPEN, "open"),
            (IMOD_OBJFLAG_SCAT, "scattered"),
            (IMOD_OBJFLAG_OFF, "nodraw"),
            (IMOD_OBJFLAG_OUT, "insideout"),
            (IMOD_OBJFLAG_FILL, "fill"),
            (IMOD_OBJFLAG_MESH, "drawmesh"),
            (IMOD_OBJFLAG_NOLINE, "nolines"),
            (IMOD_OBJFLAG_TWO_SIDE, "bothsides"),
            (IMOD_OBJFLAG_FCOLOR, "usefill"),
            (IMOD_OBJFLAG_FCOLOR_PNT, "pntusefill"),
            (IMOD_OBJFLAG_PNT_ON_SEC, "pntonsec"),
            (IMOD_OBJFLAG_ANTI_ALIAS, "antialias"),
            (IMOD_OBJFLAG_TIME, "hastimes"),
            (IMOD_OBJFLAG_USE_VALUE, "usevalue"),
            (IMOD_OBJFLAG_MCOLOR, "valcolor"),
            (IMOD_OBJFLAG_DRAW_LABEL, "drawlabel"),
            (IMOD_OBJFLAG_SCALE_WDTH, "scalewidth"),
        ] {
            if obj.flags & flag != 0 {
                writeln!(writer, "{keyword}")?;
            }
        }

        writeln!(writer, "linewidth {}", obj.linewidth)?;
        writeln!(writer, "surfsize {}", obj.surfsize)?;
        writeln!(writer, "pointsize {}", obj.pdrawsize)?;
        writeln!(writer, "axis {}", obj.axis)?;
        writeln!(writer, "drawmode {}", obj.drawmode)?;
        writeln!(writer, "width2D {}", obj.linewidth2)?;
        writeln!(writer, "symbol {}", obj.symbol)?;
        writeln!(writer, "symsize {}", obj.symsize)?;
        writeln!(writer, "symflags {}", obj.symflags)?;
        writeln!(writer, "ambient {}", obj.ambient)?;
        writeln!(writer, "diffuse {}", obj.diffuse)?;
        writeln!(writer, "specular {}", obj.specular)?;
        writeln!(writer, "shininess {}", obj.shininess)?;
        writeln!(writer, "obquality {}", obj.quality)?;
        writeln!(writer, "valblack {}", obj.valblack)?;
        writeln!(writer, "valwhite {}", obj.valwhite)?;
        writeln!(writer, "meshthick {}", obj.mesh_thickness)?;
        writeln!(writer, "matflags2 {}", obj.matflags2)?;
        writeln!(writer, "mat2 {}", obj.mat2)?;

        for (co_idx, cont) in obj.cont.iter().enumerate() {
            writeln!(
                writer,
                "contour {} {} {}",
                co_idx,
                cont.surf,
                cont.pts.len()
            )?;

            for (pt_idx, pt) in cont.pts.iter().enumerate() {
                write!(writer, "{} {} {}", pt.x, pt.y, pt.z)?;
                if let Some(size) = cont.sizes.as_ref().and_then(|sizes| sizes.get(pt_idx)) {
                    if *size >= 0.0 {
                        write!(writer, " {size}")?;
                    }
                }
                writeln!(writer)?;
            }

            if cont.flags != 0 {
                writeln!(writer, "contflags {}", cont.flags)?;
            }
            if cont.time != 0 {
                writeln!(writer, "conttime {}", cont.time)?;
            }
        }

        for (mesh_idx, mesh) in obj.mesh.iter().enumerate() {
            writeln!(
                writer,
                "mesh {} {} {}",
                mesh_idx,
                mesh.vert.len(),
                mesh.list.len()
            )?;

            for pt in &mesh.vert {
                writeln!(writer, "{} {} {}", pt.x, pt.y, pt.z)?;
            }
            for &idx in &mesh.list {
                writeln!(writer, "{idx}")?;
            }
            if mesh.flag != 0 {
                writeln!(writer, "Meshflags {}", mesh.flag)?;
            }
            if mesh.time != 0 {
                writeln!(writer, "Meshtime {}", mesh.time)?;
            }
            if mesh.surf != 0 {
                writeln!(writer, "Meshsurf {}", mesh.surf)?;
            }
        }
    }

    writeln!(writer, "# end of IMOD model")?;
    writer.flush()?;
    Ok(())
}
