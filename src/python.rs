//! PyO3 bindings for the imodfile library.
//!
//! Provides Python classes that mirror the Rust data model with full
//! read/write access.  Point data is exchanged as NumPy arrays.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use numpy::{PyArrayMethods, PyReadonlyArray2};
use pyo3::prelude::*;

use crate::error::ImodError;
use crate::model::*;

// ─── Error mapping ───────────────────────────────────────────────────────────

/// Map a model error to the closest Python exception type.
fn imod_err(e: ImodError) -> PyErr {
    match e {
        ImodError::Io(err) => PyErr::from(err),
        ImodError::InvalidMagic | ImodError::CorruptData(_) => {
            pyo3::exceptions::PyValueError::new_err(e.to_string())
        }
    }
}

/// Convert a collection length to the `i32` count stored in the model.
fn count(len: usize, what: &str) -> PyResult<i32> {
    i32::try_from(len).map_err(|_| {
        pyo3::exceptions::PyOverflowError::new_err(format!(
            "{what} count {len} does not fit in i32"
        ))
    })
}

fn stale(what: &str) -> PyErr {
    pyo3::exceptions::PyIndexError::new_err(format!(
        "{what} handle is no longer valid (the element was removed)"
    ))
}

// ═════════════════════════════════════════════════════════════════════════════
//  Shared state
// ═════════════════════════════════════════════════════════════════════════════

/// The model plus the identifiers handed out for its elements.
#[derive(Debug)]
struct Inner {
    model: Imod,
    ids: Ids,
}

/// Identity bookkeeping running parallel to the model's vectors.
///
/// Python handles cache a positional index.  Without a second check, removing
/// an earlier element makes a stale handle silently read and write whatever
/// moved into its slot.  Pairing every index with a unique id lets a handle
/// detect that and either re-resolve or raise.
#[derive(Debug, Default)]
struct Ids {
    next: u64,
    objects: Vec<u64>,
    contours: Vec<Vec<u64>>,
    meshes: Vec<Vec<u64>>,
}

impl Ids {
    fn from_model(model: &Imod) -> Self {
        let mut ids = Ids::default();
        for obj in &model.obj {
            let object_id = ids.fresh();
            ids.objects.push(object_id);
            let contours: Vec<u64> = (0..obj.cont.len()).map(|_| ids.fresh()).collect();
            let meshes: Vec<u64> = (0..obj.mesh.len()).map(|_| ids.fresh()).collect();
            ids.contours.push(contours);
            ids.meshes.push(meshes);
        }
        ids
    }

    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

impl Inner {
    // The id vectors run parallel to the model's vectors.  Every access goes
    // through `get`, so a handle that outlives its element — or any future
    // divergence between the two — raises instead of panicking across the
    // Python boundary.

    fn object(&self, index: usize) -> PyResult<&Iobj> {
        self.model.obj.get(index).ok_or_else(|| stale("object"))
    }

    fn object_mut(&mut self, index: usize) -> PyResult<&mut Iobj> {
        self.model.obj.get_mut(index).ok_or_else(|| stale("object"))
    }

    fn contour(&self, oi: usize, ci: usize) -> PyResult<&Icont> {
        self.object(oi)?
            .cont
            .get(ci)
            .ok_or_else(|| stale("contour"))
    }

    fn contour_mut(&mut self, oi: usize, ci: usize) -> PyResult<&mut Icont> {
        self.object_mut(oi)?
            .cont
            .get_mut(ci)
            .ok_or_else(|| stale("contour"))
    }

    fn mesh(&self, oi: usize, mi: usize) -> PyResult<&Imesh> {
        self.object(oi)?.mesh.get(mi).ok_or_else(|| stale("mesh"))
    }

    fn mesh_mut(&mut self, oi: usize, mi: usize) -> PyResult<&mut Imesh> {
        self.object_mut(oi)?
            .mesh
            .get_mut(mi)
            .ok_or_else(|| stale("mesh"))
    }

    fn contour_ids(&self, oi: usize) -> PyResult<&[u64]> {
        self.ids
            .contours
            .get(oi)
            .map(Vec::as_slice)
            .ok_or_else(|| stale("object"))
    }

    fn contour_ids_mut(&mut self, oi: usize) -> PyResult<&mut Vec<u64>> {
        self.ids.contours.get_mut(oi).ok_or_else(|| stale("object"))
    }

    fn mesh_ids(&self, oi: usize) -> PyResult<&[u64]> {
        self.ids
            .meshes
            .get(oi)
            .map(Vec::as_slice)
            .ok_or_else(|| stale("object"))
    }

    fn mesh_ids_mut(&mut self, oi: usize) -> PyResult<&mut Vec<u64>> {
        self.ids.meshes.get_mut(oi).ok_or_else(|| stale("object"))
    }
}

/// Locate the element a handle refers to.
///
/// The cached index is only a hint: when it no longer holds the handle's id
/// the element has moved, so fall back to a search.  `None` means the element
/// itself is gone.
fn resolve(ids: &[u64], hint: usize, id: u64) -> Option<usize> {
    if ids.get(hint) == Some(&id) {
        Some(hint)
    } else {
        ids.iter().position(|&candidate| candidate == id)
    }
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

// ═════════════════════════════════════════════════════════════════════════════
//  Helper: convert between Vec<Ipoint> and numpy (N, 3) float32 arrays
// ═════════════════════════════════════════════════════════════════════════════

/// Build an (N, 3) float32 array from a slice of Ipoints.
fn points_to_numpy<'py>(
    py: Python<'py>,
    pts: &[Ipoint],
) -> PyResult<Bound<'py, numpy::PyArray2<f32>>> {
    let flat: Vec<f32> = pts.iter().flat_map(|p| [p.x, p.y, p.z]).collect();
    numpy::PyArray::from_vec(py, flat).reshape([pts.len(), 3])
}

/// Convert an (N, 3) float32 array into model points.
fn numpy_to_points(arr: &PyReadonlyArray2<'_, f32>) -> PyResult<Vec<Ipoint>> {
    let view = arr.as_array();
    if view.shape()[1] != 3 {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "expected array of shape (N, 3)",
        ));
    }
    Ok((0..view.shape()[0])
        .map(|i| Ipoint {
            x: view[[i, 0]],
            y: view[[i, 1]],
            z: view[[i, 2]],
        })
        .collect())
}

// ─── Model ───────────────────────────────────────────────────────────────────

/// An IMOD model — the root container for objects, views, and metadata.
///
/// ```python
/// model = imodfile.load("input.mod")
/// print(model.name, model.image_size)
/// model.save("output.mod")
/// ```
#[pyclass(name = "Model")]
#[derive(Debug)]
pub struct PyModel {
    inner: Arc<Mutex<Inner>>,
}

impl PyModel {
    fn from_model(model: Imod) -> Self {
        let ids = Ids::from_model(&model);
        PyModel {
            inner: Arc::new(Mutex::new(Inner { model, ids })),
        }
    }

    fn guard(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }
}

#[pymethods]
impl PyModel {
    #[new]
    fn new() -> Self {
        PyModel::from_model(Imod::default())
    }

    /// Load a model from a file (auto-detects binary vs ASCII).
    #[staticmethod]
    fn load(path: &str) -> PyResult<Self> {
        let imod = crate::Imod::load(path).map_err(imod_err)?;
        Ok(PyModel::from_model(imod))
    }

    /// Save to a file (binary unless path ends with .txt/.ascii).
    fn save(&self, path: &str) -> PyResult<()> {
        self.guard().model.save(path).map_err(imod_err)
    }

    /// Write all contour points to a text file.
    fn save_points(&self, path: &str) -> PyResult<()> {
        self.guard().model.save_points(path)?;
        Ok(())
    }

    // ── Properties ──

    #[getter]
    fn name(&self) -> String {
        self.guard().model.name.clone()
    }
    #[setter]
    fn set_name(&self, val: String) {
        self.guard().model.name = val;
    }

    #[getter]
    fn image_size(&self) -> (i32, i32, i32) {
        let g = self.guard();
        (g.model.xmax, g.model.ymax, g.model.zmax)
    }
    #[setter]
    fn set_image_size(&self, val: (i32, i32, i32)) {
        let mut g = self.guard();
        g.model.xmax = val.0;
        g.model.ymax = val.1;
        g.model.zmax = val.2;
    }

    #[getter]
    fn pixel_size(&self) -> f32 {
        self.guard().model.pixsize
    }
    #[setter]
    fn set_pixel_size(&self, val: f32) {
        self.guard().model.pixsize = val;
    }

    #[getter]
    fn objects(&self) -> Vec<PyObject> {
        let g = self.guard();
        g.ids
            .objects
            .iter()
            .enumerate()
            .map(|(index, &id)| PyObject {
                shared: self.inner.clone(),
                index,
                id,
            })
            .collect()
    }

    /// Number of objects.
    fn __len__(&self) -> usize {
        self.guard().model.obj.len()
    }

    /// Add a new empty object.
    fn add_object(&self) -> PyResult<PyObject> {
        let mut g = self.guard();
        let id = g.ids.fresh();
        let index = g.model.obj.len();
        // Validate the stored count before mutating so a rejected insert leaves
        // the model and its id vectors in step.
        let objsize = count(index + 1, "object")?;
        g.model.obj.push(Iobj::default());
        g.model.objsize = objsize;
        g.ids.objects.push(id);
        g.ids.contours.push(Vec::new());
        g.ids.meshes.push(Vec::new());
        Ok(PyObject {
            shared: self.inner.clone(),
            index,
            id,
        })
    }

    /// Remove an object by index.
    fn remove_object(&self, index: usize) -> PyResult<()> {
        let mut g = self.guard();
        let in_range = index < g.model.obj.len()
            && index < g.ids.objects.len()
            && index < g.ids.contours.len()
            && index < g.ids.meshes.len();
        if !in_range {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "object index {index} out of range"
            )));
        }
        let objsize = count(g.model.obj.len() - 1, "object")?;
        g.model.obj.remove(index);
        g.model.objsize = objsize;
        g.ids.objects.remove(index);
        g.ids.contours.remove(index);
        g.ids.meshes.remove(index);
        Ok(())
    }

    /// Return all points as a single (N, 3) numpy array.
    fn points<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, numpy::PyArray2<f32>>> {
        let g = self.guard();
        let all: Vec<Ipoint> = g
            .model
            .obj
            .iter()
            .flat_map(|o| o.cont.iter().flat_map(|c| c.pts.iter().copied()))
            .collect();
        points_to_numpy(py, &all)
    }

    fn __repr__(&self) -> String {
        let g = self.guard();
        format!(
            "Model(name={:?}, objects={})",
            g.model.name,
            g.model.obj.len()
        )
    }
}

// ─── Object ──────────────────────────────────────────────────────────────────

/// A model object with contours, meshes, colour, and material properties.
#[pyclass(name = "Object")]
#[derive(Debug)]
pub struct PyObject {
    shared: Arc<Mutex<Inner>>,
    index: usize,
    id: u64,
}

impl PyObject {
    /// Lock the model and resolve this handle to its current object index.
    fn locate(&self) -> PyResult<(MutexGuard<'_, Inner>, usize)> {
        let g = lock(&self.shared);
        let index = resolve(&g.ids.objects, self.index, self.id).ok_or_else(|| stale("object"))?;
        Ok((g, index))
    }
}

#[pymethods]
impl PyObject {
    #[getter]
    fn name(&self) -> PyResult<String> {
        let (g, i) = self.locate()?;
        Ok(g.object(i)?.name.clone())
    }
    #[setter]
    fn set_name(&self, val: String) -> PyResult<()> {
        let (mut g, i) = self.locate()?;
        g.object_mut(i)?.name = val;
        Ok(())
    }

    #[getter]
    fn color(&self) -> PyResult<(f32, f32, f32)> {
        let (g, i) = self.locate()?;
        let o = g.object(i)?;
        Ok((o.red, o.green, o.blue))
    }
    #[setter]
    fn set_color(&self, val: (f32, f32, f32)) -> PyResult<()> {
        let (mut g, i) = self.locate()?;
        let o = g.object_mut(i)?;
        o.red = val.0;
        o.green = val.1;
        o.blue = val.2;
        Ok(())
    }

    #[getter]
    fn flags(&self) -> PyResult<u32> {
        let (g, i) = self.locate()?;
        Ok(g.object(i)?.flags)
    }
    #[setter]
    fn set_flags(&self, val: u32) -> PyResult<()> {
        let (mut g, i) = self.locate()?;
        g.object_mut(i)?.flags = val;
        Ok(())
    }

    #[getter]
    fn contours(&self) -> PyResult<Vec<PyContour>> {
        let (g, oi) = self.locate()?;
        Ok(g.contour_ids(oi)?
            .iter()
            .enumerate()
            .map(|(ci, &id)| PyContour {
                shared: self.shared.clone(),
                obj_index: oi,
                obj_id: self.id,
                index: ci,
                id,
            })
            .collect())
    }

    #[getter]
    fn meshes(&self) -> PyResult<Vec<PyMesh>> {
        let (g, oi) = self.locate()?;
        Ok(g.mesh_ids(oi)?
            .iter()
            .enumerate()
            .map(|(mi, &id)| PyMesh {
                shared: self.shared.clone(),
                obj_index: oi,
                obj_id: self.id,
                index: mi,
                id,
            })
            .collect())
    }

    fn __len__(&self) -> PyResult<usize> {
        let (g, i) = self.locate()?;
        Ok(g.object(i)?.cont.len())
    }

    /// Add a new empty contour.
    fn add_contour(&self) -> PyResult<PyContour> {
        let (mut g, oi) = self.locate()?;
        let id = g.ids.fresh();
        let contsize = count(g.object(oi)?.cont.len() + 1, "contour")?;
        let obj = g.object_mut(oi)?;
        let ci = obj.cont.len();
        obj.cont.push(Icont::default());
        obj.contsize = contsize;
        g.contour_ids_mut(oi)?.push(id);
        Ok(PyContour {
            shared: self.shared.clone(),
            obj_index: oi,
            obj_id: self.id,
            index: ci,
            id,
        })
    }

    /// Remove a contour by index.
    fn remove_contour(&self, ci: usize) -> PyResult<()> {
        let (mut g, oi) = self.locate()?;
        let cont_len = g.object(oi)?.cont.len();
        if ci >= cont_len || ci >= g.contour_ids(oi)?.len() {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "contour index {ci} out of range"
            )));
        }
        let contsize = count(cont_len - 1, "contour")?;
        let obj = g.object_mut(oi)?;
        obj.cont.remove(ci);
        obj.contsize = contsize;
        g.contour_ids_mut(oi)?.remove(ci);
        Ok(())
    }

    /// Add a new empty mesh.
    fn add_mesh(&self) -> PyResult<PyMesh> {
        let (mut g, oi) = self.locate()?;
        let id = g.ids.fresh();
        let meshsize = count(g.object(oi)?.mesh.len() + 1, "mesh")?;
        let obj = g.object_mut(oi)?;
        let mi = obj.mesh.len();
        obj.mesh.push(Imesh::default());
        obj.meshsize = meshsize;
        g.mesh_ids_mut(oi)?.push(id);
        Ok(PyMesh {
            shared: self.shared.clone(),
            obj_index: oi,
            obj_id: self.id,
            index: mi,
            id,
        })
    }

    /// Return contour points as a single (N, 3) numpy array.
    fn points<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, numpy::PyArray2<f32>>> {
        let (g, i) = self.locate()?;
        let all: Vec<Ipoint> = g
            .object(i)?
            .cont
            .iter()
            .flat_map(|c| c.pts.iter().copied())
            .collect();
        points_to_numpy(py, &all)
    }

    fn __repr__(&self) -> PyResult<String> {
        let (g, i) = self.locate()?;
        let o = g.object(i)?;
        Ok(format!(
            "Object(name={:?}, contours={}, meshes={})",
            o.name,
            o.cont.len(),
            o.mesh.len()
        ))
    }
}

// ─── Contour ────────────────────────────────────────────────────────────────

/// A contour — a series of 3-D points with optional surface/time metadata.
#[pyclass(name = "Contour")]
#[derive(Debug)]
pub struct PyContour {
    shared: Arc<Mutex<Inner>>,
    obj_index: usize,
    obj_id: u64,
    index: usize,
    id: u64,
}

impl PyContour {
    /// Lock the model and resolve this handle to its current object and
    /// contour indices.
    fn locate(&self) -> PyResult<(MutexGuard<'_, Inner>, usize, usize)> {
        let g = lock(&self.shared);
        let oi =
            resolve(&g.ids.objects, self.obj_index, self.obj_id).ok_or_else(|| stale("object"))?;
        let ci = g
            .ids
            .contours
            .get(oi)
            .and_then(|ids| resolve(ids, self.index, self.id))
            .ok_or_else(|| stale("contour"))?;
        Ok((g, oi, ci))
    }
}

#[pymethods]
impl PyContour {
    #[getter]
    fn points<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, numpy::PyArray2<f32>>> {
        let (g, oi, ci) = self.locate()?;
        points_to_numpy(py, &g.contour(oi, ci)?.pts)
    }

    #[setter]
    fn set_points(&self, arr: PyReadonlyArray2<'_, f32>) -> PyResult<()> {
        let pts = numpy_to_points(&arr)?;
        let (mut g, oi, ci) = self.locate()?;
        let psize = count(pts.len(), "contour point")?;
        let cont = g.contour_mut(oi, ci)?;
        cont.psize = psize;
        cont.pts = pts;
        // Per-point sizes describe the old points; the writer would emit a
        // chunk that no longer matches the point count.
        cont.sizes = None;
        Ok(())
    }

    #[getter]
    fn psize(&self) -> PyResult<i32> {
        let (g, oi, ci) = self.locate()?;
        Ok(g.contour(oi, ci)?.psize)
    }

    #[getter]
    fn surface(&self) -> PyResult<i32> {
        let (g, oi, ci) = self.locate()?;
        Ok(g.contour(oi, ci)?.surf)
    }
    #[setter]
    fn set_surface(&self, val: i32) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        g.contour_mut(oi, ci)?.surf = val;
        Ok(())
    }

    #[getter]
    fn time(&self) -> PyResult<i32> {
        let (g, oi, ci) = self.locate()?;
        Ok(g.contour(oi, ci)?.time)
    }
    #[setter]
    fn set_time(&self, val: i32) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        g.contour_mut(oi, ci)?.time = val;
        Ok(())
    }

    #[getter]
    fn flags(&self) -> PyResult<u32> {
        let (g, oi, ci) = self.locate()?;
        Ok(g.contour(oi, ci)?.flags)
    }
    #[setter]
    fn set_flags(&self, val: u32) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        g.contour_mut(oi, ci)?.flags = val;
        Ok(())
    }

    fn __repr__(&self) -> PyResult<String> {
        let (g, oi, ci) = self.locate()?;
        let c = g.contour(oi, ci)?;
        Ok(format!("Contour(points={}, surface={})", c.psize, c.surf))
    }
}

// ─── Mesh ────────────────────────────────────────────────────────────────────

/// A mesh with vertices and an index list.
#[pyclass(name = "Mesh")]
#[derive(Debug)]
pub struct PyMesh {
    shared: Arc<Mutex<Inner>>,
    obj_index: usize,
    obj_id: u64,
    index: usize,
    id: u64,
}

impl PyMesh {
    /// Lock the model and resolve this handle to its current object and mesh
    /// indices.
    fn locate(&self) -> PyResult<(MutexGuard<'_, Inner>, usize, usize)> {
        let g = lock(&self.shared);
        let oi =
            resolve(&g.ids.objects, self.obj_index, self.obj_id).ok_or_else(|| stale("object"))?;
        let mi = g
            .ids
            .meshes
            .get(oi)
            .and_then(|ids| resolve(ids, self.index, self.id))
            .ok_or_else(|| stale("mesh"))?;
        Ok((g, oi, mi))
    }
}

#[pymethods]
impl PyMesh {
    #[getter]
    fn vertices<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, numpy::PyArray2<f32>>> {
        let (g, oi, mi) = self.locate()?;
        points_to_numpy(py, &g.mesh(oi, mi)?.vert)
    }

    #[setter]
    fn set_vertices(&self, arr: PyReadonlyArray2<'_, f32>) -> PyResult<()> {
        let verts = numpy_to_points(&arr)?;
        let (mut g, oi, mi) = self.locate()?;
        let vsize = count(verts.len(), "mesh vertex")?;
        let m = g.mesh_mut(oi, mi)?;
        m.vsize = vsize;
        m.vert = verts;
        Ok(())
    }

    #[getter]
    fn indices(&self) -> PyResult<Vec<i32>> {
        let (g, oi, mi) = self.locate()?;
        Ok(g.mesh(oi, mi)?.list.clone())
    }
    #[setter]
    fn set_indices(&self, val: Vec<i32>) -> PyResult<()> {
        let (mut g, oi, mi) = self.locate()?;
        let lsize = count(val.len(), "mesh index")?;
        let m = g.mesh_mut(oi, mi)?;
        m.lsize = lsize;
        m.list = val;
        Ok(())
    }

    fn __repr__(&self) -> PyResult<String> {
        let (g, oi, mi) = self.locate()?;
        let m = g.mesh(oi, mi)?;
        Ok(format!("Mesh(vertices={}, indices={})", m.vsize, m.lsize))
    }
}

// ═════════════════════════════════════════════════════════════════════════════
//  Module registration
// ═════════════════════════════════════════════════════════════════════════════

/// IMOD model file decoder/encoder — Python bindings.
///
/// ```python
/// import imodfile
///
/// # Load a model
/// model = imodfile.load("cells.mod")
/// print(model.name)
///
/// # Read objects and their contours
/// for obj in model.objects:
///     print(obj.name)
///     for cont in obj.contours:
///         pts = cont.points  # (N, 3) numpy array
///
/// # Create new content
/// obj = model.add_object()
/// obj.name = "mitochondria"
/// cont = obj.add_contour()
/// cont.points = numpy.array([[0,0,0],[1,0,0],[0,1,0]], dtype=numpy.float32)
///
/// model.save("output.mod")
/// ```
#[pymodule]
fn imodfile(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // NumPy is a hard runtime dependency of the array-based API. Import it
    // eagerly so a missing install fails with a clear error at import time
    // rather than a panic on first use of `.points`.
    m.py().import("numpy")?;

    // PyO3 keeps `__all__` in sync with these registrations automatically.
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;

    m.add_class::<PyModel>()?;
    m.add_class::<PyObject>()?;
    m.add_class::<PyContour>()?;
    m.add_class::<PyMesh>()?;

    m.add_function(wrap_pyfunction!(load_py, m)?)?;

    Ok(())
}

#[pyfunction(name = "load")]
fn load_py(path: &str) -> PyResult<PyModel> {
    PyModel::load(path)
}
