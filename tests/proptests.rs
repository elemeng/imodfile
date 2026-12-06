//! Property-based roundtrip tests using proptest.
//!
//! Generates random valid models and verifies that:
//!   - Binary write → binary read preserves all structure
//!   - Writing a re-read model reproduces the same bytes
//!   - Cached `*size` fields are ignored in favour of the vectors

use std::io::Cursor;

use imodfile::model::IMOD_MESHFLAG_THICKNESS;
use imodfile::*;
use proptest::prelude::*;

// ── Strategies ──

/// Strategy for generating an `Ipoint` with coordinates in [-1000, 1000].
fn any_point() -> impl Strategy<Value = Ipoint> {
    (
        -1000.0f32..=1000.0,
        -1000.0f32..=1000.0,
        -1000.0f32..=1000.0,
    )
        .prop_map(|(x, y, z)| Ipoint { x, y, z })
}

/// Strategy for generating a valid `Icont` where `psize` matches `pts.len()`
/// and the optional per-point sizes have the same length as the points.
fn valid_contour() -> impl Strategy<Value = Icont> {
    (
        proptest::collection::vec(any_point(), 0..=10),
        proptest::collection::vec(-1.0f32..=10.0, 10),
        any::<bool>(),
        any::<u32>(),
        any::<i32>(),
        any::<i32>(),
    )
        .prop_map(|(pts, mut sizes, with_sizes, flags, time, surf)| {
            sizes.resize(pts.len(), -1.0);
            Icont {
                psize: pts.len() as i32,
                sizes: (with_sizes && !sizes.is_empty()).then_some(sizes),
                pts,
                flags,
                time,
                surf,
                ..Icont::default()
            }
        })
}

/// Strategy for generating a mesh, including thickness meshes.
fn valid_mesh() -> impl Strategy<Value = Imesh> {
    (
        proptest::collection::vec(any_point(), 0..=8),
        proptest::collection::vec(-30i32..=8, 0..=12),
        any::<u32>(),
        any::<u16>(),
        any::<u16>(),
    )
        .prop_map(|(vert, list, flag, time, surf)| Imesh {
            vsize: vert.len() as i32,
            lsize: list.len() as i32,
            vert,
            list,
            flag,
            time,
            surf,
            ..Imesh::default()
        })
}

/// Strategy for generating a valid `Iobj` where `contsize` matches `cont.len()`.
fn valid_object() -> impl Strategy<Value = Iobj> {
    (
        "[A-Za-z0-9_ ]{0,32}",
        proptest::collection::vec(valid_contour(), 0..=5),
        proptest::collection::vec(valid_mesh(), 0..=3),
        any::<u32>(),
        0.0f32..=1.0,
        0.0f32..=1.0,
        0.0f32..=1.0,
    )
        .prop_map(|(name, cont, mesh, flags, red, green, blue)| {
            let contsize = cont.len() as i32;
            let meshsize = mesh
                .iter()
                .filter(|m| m.flag & IMOD_MESHFLAG_THICKNESS == 0)
                .count() as i32;
            Iobj {
                name,
                cont,
                contsize,
                mesh,
                meshsize,
                flags,
                red,
                green,
                blue,
                ..Iobj::default()
            }
        })
}

/// Strategy for generating a valid `Imod` where `objsize` matches `obj.len()`.
fn valid_model() -> impl Strategy<Value = Imod> {
    (
        "[A-Za-z0-9_ ]{0,32}",
        proptest::collection::vec(valid_object(), 0..=5),
        proptest::collection::vec(
            (
                "[A-Za-z0-9_ ]{0,16}",
                -180.0f32..=180.0f32,
                0.1f32..=100.0f32,
            )
                .prop_map(|(label, fovy, rad)| Iview {
                    label,
                    fovy,
                    rad,
                    ..Iview::default()
                }),
            0..=2,
        ),
        any::<u32>(),
        -1000i32..=1000,
        -1000i32..=1000,
        -1000i32..=1000,
    )
        .prop_map(|(name, obj, view, flags, xmax, ymax, zmax)| Imod {
            name,
            objsize: obj.len() as i32,
            viewsize: view.len() as i32,
            obj,
            view,
            flags,
            xmax,
            ymax,
            zmax,
            ..Imod::default()
        })
}

/// A valid model whose cached `*size` fields no longer match its vectors.
fn stale_count_model() -> impl Strategy<Value = Imod> {
    valid_model().prop_map(|mut model| {
        model.objsize = -7;
        for obj in &mut model.obj {
            obj.contsize = 99;
            obj.meshsize = -3;
            for cont in &mut obj.cont {
                cont.psize = -1;
            }
            for mesh in &mut obj.mesh {
                mesh.vsize = 42;
                mesh.lsize = -9;
            }
        }
        model
    })
}

// ── Property tests ──

proptest! {
    /// Binary write → binary read should preserve every structural field
    /// for every valid generated model.
    #[test]
    fn binary_roundtrip(model in valid_model()) {
        let mut buf = Vec::new();
        let mut cursor = Cursor::new(&mut buf);
        prop_assert!(write_binary(&mut cursor, &model).is_ok());

        cursor.set_position(0);
        let model2 = read_binary(&mut cursor).expect("read_binary failed");

        // ── Top-level model fields ──
        prop_assert_eq!(&model.name, &model2.name);
        prop_assert_eq!(model.objsize, model2.objsize);
        prop_assert_eq!(model.xmax, model2.xmax);
        prop_assert_eq!(model.ymax, model2.ymax);
        prop_assert_eq!(model.zmax, model2.zmax);

        // The binary writer always ORs these three flags into the stored value
        // (see writer.rs `write_binary`), so we must account for that.
        let expected_flags = model.flags
            | IMODF_MAT1_IS_BYTES
            | IMODF_MULTIPLE_CLIP
            | IMODF_HAS_MESH_THICK;
        prop_assert_eq!(expected_flags, model2.flags);

        prop_assert_eq!(model.obj.len(), model2.obj.len());
        prop_assert_eq!(model.view.len(), model2.view.len());
        for (vi, (v1, v2)) in model.view.iter().zip(model2.view.iter()).enumerate() {
            prop_assert_eq!(&v1.label, &v2.label, "view {} label", vi);
            prop_assert_eq!(v1.fovy, v2.fovy, "view {} fovy", vi);
            prop_assert_eq!(v1.rad, v2.rad, "view {} rad", vi);
        }

        // ── Each object ──
        for (oi, (o1, o2)) in model.obj.iter().zip(model2.obj.iter()).enumerate() {
            prop_assert_eq!(&o1.name, &o2.name, "obj {} name mismatch", oi);
            prop_assert_eq!(o1.contsize, o2.contsize, "obj {} contsize mismatch", oi);
            prop_assert_eq!(o1.meshsize, o2.meshsize, "obj {} meshsize mismatch", oi);
            prop_assert_eq!(o1.red, o2.red, "obj {} red mismatch", oi);
            prop_assert_eq!(o1.green, o2.green, "obj {} green mismatch", oi);
            prop_assert_eq!(o1.blue, o2.blue, "obj {} blue mismatch", oi);
            prop_assert_eq!(o1.flags, o2.flags, "obj {} flags mismatch", oi);
            prop_assert_eq!(o1.cont.len(), o2.cont.len(), "obj {} cont len mismatch", oi);
            prop_assert_eq!(o1.mesh.len(), o2.mesh.len(), "obj {} mesh len mismatch", oi);

            // ── Each contour ──
            for (ci, (c1, c2)) in o1.cont.iter().zip(o2.cont.iter()).enumerate() {
                prop_assert_eq!(c1.psize, c2.psize, "obj {} cont {} psize mismatch", oi, ci);
                prop_assert_eq!(c1.surf, c2.surf, "obj {} cont {} surf mismatch", oi, ci);
                prop_assert_eq!(c1.flags, c2.flags, "obj {} cont {} flags mismatch", oi, ci);
                prop_assert_eq!(c1.time, c2.time, "obj {} cont {} time mismatch", oi, ci);
                prop_assert_eq!(c1.pts.len(), c2.pts.len(), "obj {} cont {} pts len mismatch", oi, ci);
                prop_assert_eq!(&c1.sizes, &c2.sizes, "obj {} cont {} sizes mismatch", oi, ci);

                for (pi, (p1, p2)) in c1.pts.iter().zip(c2.pts.iter()).enumerate() {
                    prop_assert_eq!(p1.x, p2.x, "obj {} cont {} pt {} x", oi, ci, pi);
                    prop_assert_eq!(p1.y, p2.y, "obj {} cont {} pt {} y", oi, ci, pi);
                    prop_assert_eq!(p1.z, p2.z, "obj {} cont {} pt {} z", oi, ci, pi);
                }
            }

            // ── Each mesh ──
            for (mi, (m1, m2)) in o1.mesh.iter().zip(o2.mesh.iter()).enumerate() {
                prop_assert_eq!(m1.vsize, m2.vsize, "obj {} mesh {} vsize", oi, mi);
                prop_assert_eq!(m1.lsize, m2.lsize, "obj {} mesh {} lsize", oi, mi);
                prop_assert_eq!(m1.flag, m2.flag, "obj {} mesh {} flag", oi, mi);
                prop_assert_eq!(m1.time, m2.time, "obj {} mesh {} time", oi, mi);
                prop_assert_eq!(m1.surf, m2.surf, "obj {} mesh {} surf", oi, mi);
                prop_assert_eq!(&m1.list, &m2.list, "obj {} mesh {} list", oi, mi);
                prop_assert_eq!(m1.vert.len(), m2.vert.len(), "obj {} mesh {} verts", oi, mi);
                for (vi, (p1, p2)) in m1.vert.iter().zip(m2.vert.iter()).enumerate() {
                    prop_assert_eq!(p1.x, p2.x, "obj {} mesh {} vert {} x", oi, mi, vi);
                    prop_assert_eq!(p1.y, p2.y, "obj {} mesh {} vert {} y", oi, mi, vi);
                    prop_assert_eq!(p1.z, p2.z, "obj {} mesh {} vert {} z", oi, mi, vi);
                }
            }
        }
    }

    /// Writing a model that was just read back must reproduce the same bytes,
    /// which pins down every reader/writer asymmetry.
    #[test]
    fn binary_output_is_stable(model in valid_model()) {
        let mut first = Vec::new();
        prop_assert!(write_binary(&mut Cursor::new(&mut first), &model).is_ok());

        let reread = read_binary(&mut Cursor::new(&first)).expect("read_binary failed");

        let mut second = Vec::new();
        prop_assert!(write_binary(&mut Cursor::new(&mut second), &reread).is_ok());

        prop_assert_eq!(first.len(), second.len(), "encoded length changed");
        prop_assert!(first == second, "write→read→write is not byte-stable");
    }

    /// Counts written to the file come from the vectors, so stale `*size`
    /// fields must not change what a reader sees.
    #[test]
    fn stale_counts_do_not_corrupt_the_file(model in stale_count_model()) {
        let mut buf = Vec::new();
        prop_assert!(write_binary(&mut Cursor::new(&mut buf), &model).is_ok());

        let model2 = read_binary(&mut Cursor::new(&buf)).expect("read_binary failed");

        prop_assert_eq!(model2.objsize as usize, model.obj.len());
        prop_assert_eq!(model2.obj.len(), model.obj.len());

        for (oi, (o1, o2)) in model.obj.iter().zip(model2.obj.iter()).enumerate() {
            prop_assert_eq!(o2.contsize as usize, o1.cont.len(), "obj {} contsize", oi);
            prop_assert_eq!(o2.cont.len(), o1.cont.len(), "obj {} contours", oi);
            prop_assert_eq!(o2.mesh.len(), o1.mesh.len(), "obj {} meshes", oi);

            for (ci, (c1, c2)) in o1.cont.iter().zip(o2.cont.iter()).enumerate() {
                prop_assert_eq!(c2.psize as usize, c1.pts.len(), "obj {} cont {}", oi, ci);
                prop_assert_eq!(c2.pts.len(), c1.pts.len(), "obj {} cont {} points", oi, ci);
            }
            for (mi, (m1, m2)) in o1.mesh.iter().zip(o2.mesh.iter()).enumerate() {
                prop_assert_eq!(m2.vsize as usize, m1.vert.len(), "obj {} mesh {}", oi, mi);
                prop_assert_eq!(m2.lsize as usize, m1.list.len(), "obj {} mesh {} list", oi, mi);
            }
        }
    }
}
