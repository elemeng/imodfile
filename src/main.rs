use std::ffi::OsString;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use imodfile::{Imod, ImodError, ImodResult, read_ascii, write_ascii, write_binary};

const USAGE: &str = r#"imodfile — IMOD model file decoder/encoder

USAGE:
  imodfile <input.mod>                     # dump model info
  imodfile <input.mod> <output.mod>        # copy/convert
  imodfile <input.mod> --ascii             # write ASCII to stdout
  imodfile <input.mod> output.txt          # write as ASCII (.txt/.ascii)
  imodfile <input.mod> output.txt --points # save point coordinates to file
  imodfile <input.mod> --ascii-in          # read as ASCII (if extension not .txt)
  imodfile <input.mod> --points            # dump all point coordinates to stdout

FLAGS:
  --ascii, --to-ascii    write output in ASCII format
  --ascii-in             force reading input as ASCII
  --points               print all points (one per line, empty row between contours)
  -h, --help             print this help"#;

/// Write a line to stdout.  `println!` would panic when stdout is closed.
fn out_line(args: std::fmt::Arguments<'_>) -> std::io::Result<()> {
    writeln!(std::io::stdout().lock(), "{args}")
}

/// Write a line to stderr; failing to report an error cannot itself be reported.
fn err_line(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr().lock(), "{args}");
}

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        err_line(format_args!("{USAGE}"));
        std::process::exit(2);
    }

    let mut positional: Vec<&OsString> = Vec::new();
    let mut to_ascii = false;
    let mut ascii_in = false;
    let mut dump_points = false;

    for arg in &args {
        match arg.to_str() {
            Some("-h" | "--help") => {
                if let Err(e) = out_line(format_args!("{USAGE}")) {
                    err_line(format_args!("Error: {e}"));
                    std::process::exit(1);
                }
                return;
            }
            Some("--ascii" | "--to-ascii") => to_ascii = true,
            Some("--ascii-in") => ascii_in = true,
            Some("--points") => dump_points = true,
            Some(flag) if flag.starts_with('-') => {
                err_line(format_args!("Error: unknown flag {flag}\n\n{USAGE}"));
                std::process::exit(2);
            }
            // Non-UTF-8 arguments can only be paths.
            _ => positional.push(arg),
        }
    }

    let Some(input) = positional.first() else {
        err_line(format_args!("Error: missing input file\n\n{USAGE}"));
        std::process::exit(2);
    };
    if positional.len() > 2 {
        err_line(format_args!("Error: too many arguments\n\n{USAGE}"));
        std::process::exit(2);
    }
    let output = positional.get(1).copied();

    let model = match read_model(Path::new(input), ascii_in) {
        Ok(model) => model,
        Err(e) => {
            err_line(format_args!("Error: {e}"));
            std::process::exit(1);
        }
    };

    let result = match (output, dump_points) {
        (Some(out), true) => write_points_to_file(&model, Path::new(out)),
        (Some(out), false) => {
            let out = Path::new(out);
            let want_ascii = to_ascii || has_ascii_extension(out);
            write_model(out, &model, want_ascii).map(|()| {
                err_line(format_args!(
                    "Wrote {} with {} objects, {} views",
                    out.display(),
                    model.obj.len(),
                    model.view.len()
                ));
            })
        }
        (None, true) => {
            let pts = model.to_points();
            if pts.is_empty() {
                err_line(format_args!("(no points)"));
                Ok(())
            } else {
                let mut out = std::io::stdout().lock();
                write!(out, "{pts}")
                    .and_then(|()| out.flush())
                    .map_err(ImodError::Io)
            }
        }
        (None, false) if to_ascii => {
            let stdout = std::io::stdout();
            let mut writer = BufWriter::new(stdout.lock());
            write_ascii(&mut writer, &model).and_then(|()| writer.flush().map_err(ImodError::Io))
        }
        (None, false) => print_summary(&model).map_err(ImodError::Io),
    };

    if let Err(e) = result {
        err_line(format_args!("Error: {e}"));
        std::process::exit(1);
    }
}

fn has_ascii_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("txt") || ext.eq_ignore_ascii_case("ascii"))
}

fn write_points_to_file(model: &Imod, path: &Path) -> ImodResult<()> {
    let file = create(path)?;
    let mut writer = BufWriter::new(file);
    model.write_points(&mut writer)?;
    writer.flush()?;
    let total: usize = model
        .obj
        .iter()
        .flat_map(|o| &o.cont)
        .map(|c| c.pts.len())
        .sum();
    err_line(format_args!("Wrote {total} points"));
    Ok(())
}

fn open(path: &Path) -> ImodResult<std::fs::File> {
    std::fs::File::open(path).map_err(|e| {
        ImodError::Io(std::io::Error::new(
            e.kind(),
            format!("cannot open {}: {e}", path.display()),
        ))
    })
}

fn create(path: &Path) -> ImodResult<std::fs::File> {
    std::fs::File::create(path).map_err(|e| {
        ImodError::Io(std::io::Error::new(
            e.kind(),
            format!("cannot create {}: {e}", path.display()),
        ))
    })
}

fn read_model(path: &Path, force_ascii: bool) -> ImodResult<Imod> {
    if force_ascii {
        let mut reader = BufReader::new(open(path)?);
        return read_ascii(&mut reader);
    }
    Imod::load(path)
}

fn write_model(path: &Path, model: &Imod, ascii: bool) -> ImodResult<()> {
    let mut writer = BufWriter::new(create(path)?);
    if ascii {
        write_ascii(&mut writer, model)?;
    } else {
        write_binary(&mut writer, model)?;
    }
    writer.flush()?;
    Ok(())
}

fn print_summary(model: &Imod) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "IMOD Model: {}", model.name)?;
    writeln!(out, "  Objects: {}", model.obj.len())?;
    writeln!(out, "  Views:   {}", model.view.len())?;
    writeln!(
        out,
        "  Size:    {} x {} x {}",
        model.xmax, model.ymax, model.zmax
    )?;
    writeln!(
        out,
        "  Offset:  {} {} {}",
        model.xoffset, model.yoffset, model.zoffset
    )?;
    writeln!(
        out,
        "  Scale:   {} {} {}",
        model.xscale, model.yscale, model.zscale
    )?;
    writeln!(out, "  Pixsize: {}", model.pixsize)?;
    writeln!(
        out,
        "  Angles:  {} {} {}",
        model.alpha, model.beta, model.gamma
    )?;
    writeln!(out, "  Flags:   0x{:08x}", model.flags)?;
    writeln!(out, "  Slicer angles: {}", model.slicer_angles.len())?;
    if let Some(ref ref_img) = model.ref_image {
        writeln!(out, "  Ref image: present")?;
        writeln!(
            out,
            "    cscale: {} {} {}",
            ref_img.cscale.x, ref_img.cscale.y, ref_img.cscale.z
        )?;
    }

    for (i, obj) in model.obj.iter().enumerate() {
        writeln!(out)?;
        writeln!(out, "  Object {i}: {}", obj.name)?;
        writeln!(
            out,
            "    Contours: {}  Meshes: {}  Surfsize: {}",
            obj.cont.len(),
            obj.mesh.len(),
            obj.surfsize
        )?;
        writeln!(
            out,
            "    Color: {} {} {}  trans={}",
            obj.red, obj.green, obj.blue, obj.trans
        )?;
        writeln!(
            out,
            "    drawmode={}  linewidth={}  pdrawsize={}",
            obj.drawmode, obj.linewidth, obj.pdrawsize
        )?;
        writeln!(out, "    Flags: 0x{:08x}", obj.flags)?;

        let total_pts: usize = obj.cont.iter().map(|c| c.pts.len()).sum();
        writeln!(out, "    Total points: {total_pts}")?;

        let show = obj.cont.len().min(5);
        for (ci, c) in obj.cont.iter().take(show).enumerate() {
            let first_z = c.pts.first().map_or(0.0, |p| p.z);
            let last_z = c.pts.last().map_or(0.0, |p| p.z);
            writeln!(
                out,
                "      Contour {ci} ({} pts): flags=0x{:x} time={} surf={} z_range={}..{}",
                c.pts.len(),
                c.flags,
                c.time,
                c.surf,
                first_z,
                last_z,
            )?;
        }
        if obj.cont.len() > show {
            writeln!(out, "      ... and {} more contours", obj.cont.len() - show)?;
        }

        for (mi, m) in obj.mesh.iter().enumerate() {
            writeln!(
                out,
                "      Mesh {mi}: {} verts, {} indices, flag=0x{:x}",
                m.vert.len(),
                m.list.len(),
                m.flag
            )?;
        }
    }

    if !model.view.is_empty() {
        writeln!(out)?;
        writeln!(out, "  Views:")?;
        for (i, v) in model.view.iter().enumerate() {
            writeln!(out, "    View {i}: fovy={} label='{}'", v.fovy, v.label)?;
        }
    }

    out.flush()
}
