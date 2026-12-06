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

/// Per-point size meaning "use the default line width".
const DEFAULT_POINT_SIZE: f32 = -1.0;

/// Resolve a possibly negative Python index against a collection length.
fn index_of(index: isize, len: usize, what: &str) -> PyResult<usize> {
    let resolved = if index < 0 {
        index + len as isize
    } else {
        index
    };
    match usize::try_from(resolved) {
        Ok(i) if i < len => Ok(i),
        _ => Err(pyo3::exceptions::PyIndexError::new_err(format!(
            "{what} index {index} out of range ({len})"
        ))),
    }
}

/// Resolve an insertion index: `0..=len`, with negatives counting from the end.
fn insert_index_of(index: isize, len: usize, what: &str) -> PyResult<usize> {
    let resolved = if index < 0 {
        index + len as isize
    } else {
        index
    };
    match usize::try_from(resolved) {
        Ok(i) if i <= len => Ok(i),
        _ => Err(pyo3::exceptions::PyIndexError::new_err(format!(
            "{what} index {index} out of range (0..={len})"
        ))),
    }
}

/// Mirror a point insertion in the per-point size list.
///
/// The reader rejects a `SIZE` chunk whose length disagrees with the point
/// count, so a list that has fallen out of step is dropped instead of being
/// written out.  Call before the point itself is inserted.
fn sizes_insert(cont: &mut Icont, index: usize) {
    let len = cont.pts.len();
    if cont.sizes.as_ref().is_none_or(|sizes| sizes.len() != len) {
        cont.sizes = None;
        return;
    }
    if let Some(sizes) = cont.sizes.as_mut() {
        sizes.insert(index, DEFAULT_POINT_SIZE);
    }
}

/// Mirror a point removal in the per-point size list.  Call before the point
/// itself is removed.
fn sizes_remove(cont: &mut Icont, index: usize) {
    let len = cont.pts.len();
    if cont.sizes.as_ref().is_none_or(|sizes| sizes.len() != len) {
        cont.sizes = None;
        return;
    }
    if let Some(sizes) = cont.sizes.as_mut() {
        sizes.remove(index);
    }
}

/// Keep a mesh index list addressing the same vertices after an insertion.
///
/// Sentinel entries (end-of-list, polygon markers) are negative and therefore
/// left alone.
fn remap_indices_after_insert(list: &mut [i32], inserted: usize) {
    let inserted = i32::try_from(inserted).unwrap_or(i32::MAX);
    for entry in list.iter_mut() {
        if *entry >= inserted {
            *entry = entry.saturating_add(1);
        }
    }
}

/// Drop the index entries of a removed vertex and shift the rest down.
fn remap_indices_after_remove(list: &mut Vec<i32>, removed: usize) {
    let removed = i32::try_from(removed).unwrap_or(i32::MAX);
    list.retain(|entry| *entry != removed);
    for entry in list.iter_mut() {
        if *entry > removed {
            *entry = entry.saturating_sub(1);
        }
    }
}

/// The object header counts only non-thickness meshes.
fn real_mesh_count(obj: &Iobj) -> usize {
    obj.mesh
        .iter()
        .filter(|mesh| mesh.flag & IMOD_MESHFLAG_THICKNESS == 0)
        .count()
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
    ///
    /// The array is a fresh copy that concatenates every contour of every
    /// object in order, so writing into it does not change the model and the
    /// rows carry no contour provenance.  Use [`Object.contour_points`] or
    /// `contour.points` for per-contour data.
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

    /// General-purpose storage attached to the model.
    ///
    /// The returned [`Store`] is a copy; assign it back to persist changes.
    #[getter]
    fn store(&self) -> PyStore {
        PyStore {
            store: self.guard().model.store.clone(),
        }
    }
    #[setter]
    fn set_store(&self, val: PyStore) {
        self.guard().model.store = val.store;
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
        // The header counts real meshes only, and the new mesh is a real one.
        let meshsize = count(real_mesh_count(g.object(oi)?) + 1, "mesh")?;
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

    /// Remove a mesh by index.
    fn remove_mesh(&self, mi: usize) -> PyResult<()> {
        let (mut g, oi) = self.locate()?;
        let obj = g.object(oi)?;
        let mesh_len = obj.mesh.len();
        if mi >= mesh_len || mi >= g.mesh_ids(oi)?.len() {
            return Err(pyo3::exceptions::PyIndexError::new_err(format!(
                "mesh index {mi} out of range"
            )));
        }
        let was_real = obj
            .mesh
            .get(mi)
            .is_some_and(|mesh| mesh.flag & IMOD_MESHFLAG_THICKNESS == 0);
        let meshsize = count(real_mesh_count(obj) - usize::from(was_real), "mesh")?;
        let obj = g.object_mut(oi)?;
        obj.mesh.remove(mi);
        obj.meshsize = meshsize;
        g.mesh_ids_mut(oi)?.remove(mi);
        Ok(())
    }

    /// Return contour points as a single (N, 3) numpy array.
    ///
    /// The array is a fresh copy that concatenates every contour in order, so
    /// writing into it does not change the model and the rows carry no contour
    /// provenance.  Use [`contour_points`] or `contour.points` instead when the
    /// contour a point belongs to matters.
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

    /// Return the points of each contour as its own (N, 3) numpy array.
    fn contour_points<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Vec<Bound<'py, numpy::PyArray2<f32>>>> {
        let (g, i) = self.locate()?;
        g.object(i)?
            .cont
            .iter()
            .map(|cont| points_to_numpy(py, &cont.pts))
            .collect()
    }

    /// Optional label list attached to this object.
    ///
    /// The returned [`Label`] is a copy; assign it back to persist changes.
    #[getter]
    fn label(&self) -> PyResult<Option<PyLabel>> {
        let (g, i) = self.locate()?;
        Ok(g.object(i)?.label.clone().map(|label| PyLabel { label }))
    }
    #[setter]
    fn set_label(&self, val: Option<PyLabel>) -> PyResult<()> {
        let (mut g, i) = self.locate()?;
        g.object_mut(i)?.label = val.map(|label| label.label);
        Ok(())
    }

    /// General-purpose storage attached to this object.
    ///
    /// The returned [`Store`] is a copy; assign it back to persist changes.
    #[getter]
    fn store(&self) -> PyResult<PyStore> {
        let (g, i) = self.locate()?;
        Ok(PyStore {
            store: g.object(i)?.store.clone(),
        })
    }
    #[setter]
    fn set_store(&self, val: PyStore) -> PyResult<()> {
        let (mut g, i) = self.locate()?;
        g.object_mut(i)?.store = val.store;
        Ok(())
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
    /// The contour's points as an (N, 3) numpy array.
    ///
    /// The array is a fresh copy; assign to this property to replace the
    /// points.  Use [`point`]/[`set_point`]/[`add_point`] and friends to edit
    /// individual points.
    #[getter]
    fn points<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, numpy::PyArray2<f32>>> {
        let (g, oi, ci) = self.locate()?;
        points_to_numpy(py, &g.contour(oi, ci)?.pts)
    }

    /// Replace every point.
    ///
    /// Per-point sizes are kept only when the new array has the same length;
    /// otherwise they no longer describe the points and are dropped.
    #[setter]
    fn set_points(&self, arr: PyReadonlyArray2<'_, f32>) -> PyResult<()> {
        let pts = numpy_to_points(&arr)?;
        let (mut g, oi, ci) = self.locate()?;
        let psize = count(pts.len(), "contour point")?;
        let cont = g.contour_mut(oi, ci)?;
        if cont
            .sizes
            .as_ref()
            .is_some_and(|sizes| sizes.len() != pts.len())
        {
            cont.sizes = None;
        }
        cont.psize = psize;
        cont.pts = pts;
        Ok(())
    }

    /// Number of points.
    fn __len__(&self) -> PyResult<usize> {
        let (g, oi, ci) = self.locate()?;
        Ok(g.contour(oi, ci)?.pts.len())
    }

    /// Coordinates of one point as `(x, y, z)`; negative indices count from
    /// the end.
    fn point(&self, index: isize) -> PyResult<(f32, f32, f32)> {
        let (g, oi, ci) = self.locate()?;
        let cont = g.contour(oi, ci)?;
        let i = index_of(index, cont.pts.len(), "point")?;
        let pt = &cont.pts[i];
        Ok((pt.x, pt.y, pt.z))
    }

    /// Move one point; per-point sizes are left untouched.
    fn set_point(&self, index: isize, xyz: (f32, f32, f32)) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        let cont = g.contour_mut(oi, ci)?;
        let i = index_of(index, cont.pts.len(), "point")?;
        cont.pts[i] = Ipoint {
            x: xyz.0,
            y: xyz.1,
            z: xyz.2,
        };
        Ok(())
    }

    /// Append a point.
    fn add_point(&self, xyz: (f32, f32, f32)) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        let cont = g.contour_mut(oi, ci)?;
        let psize = count(cont.pts.len() + 1, "contour point")?;
        let index = cont.pts.len();
        sizes_insert(cont, index);
        cont.pts.push(Ipoint {
            x: xyz.0,
            y: xyz.1,
            z: xyz.2,
        });
        cont.psize = psize;
        Ok(())
    }

    /// Insert a point before `index`; `index` may equal the point count to
    /// append.
    fn insert_point(&self, index: isize, xyz: (f32, f32, f32)) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        let cont = g.contour_mut(oi, ci)?;
        let psize = count(cont.pts.len() + 1, "contour point")?;
        let i = insert_index_of(index, cont.pts.len(), "point")?;
        sizes_insert(cont, i);
        cont.pts.insert(
            i,
            Ipoint {
                x: xyz.0,
                y: xyz.1,
                z: xyz.2,
            },
        );
        cont.psize = psize;
        Ok(())
    }

    /// Remove a point and return its coordinates.
    fn remove_point(&self, index: isize) -> PyResult<(f32, f32, f32)> {
        let (mut g, oi, ci) = self.locate()?;
        let cont = g.contour_mut(oi, ci)?;
        let len = cont.pts.len();
        let i = index_of(index, len, "point")?;
        let psize = count(len - 1, "contour point")?;
        sizes_remove(cont, i);
        let pt = cont.pts.remove(i);
        cont.psize = psize;
        Ok((pt.x, pt.y, pt.z))
    }

    /// Drop every point, along with any per-point sizes.
    fn clear_points(&self) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        let cont = g.contour_mut(oi, ci)?;
        cont.pts.clear();
        cont.sizes = None;
        cont.psize = 0;
        Ok(())
    }

    /// Per-point sizes for variable-width display, or `None`.
    ///
    /// A list must hold one value per point; `-1.0` means "default width".
    #[getter]
    fn sizes(&self) -> PyResult<Option<Vec<f32>>> {
        let (g, oi, ci) = self.locate()?;
        Ok(g.contour(oi, ci)?.sizes.clone())
    }
    #[setter]
    fn set_sizes(&self, val: Option<Vec<f32>>) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        let cont = g.contour_mut(oi, ci)?;
        if let Some(sizes) = val.as_ref() {
            let points = cont.pts.len();
            if sizes.len() != points {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "sizes holds {} values but the contour has {points} points",
                    sizes.len()
                )));
            }
        }
        cont.sizes = val;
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

    /// Optional label list attached to this contour.
    ///
    /// The returned [`Label`] is a copy; assign it back to persist changes.
    #[getter]
    fn label(&self) -> PyResult<Option<PyLabel>> {
        let (g, oi, ci) = self.locate()?;
        Ok(g.contour(oi, ci)?
            .label
            .clone()
            .map(|label| PyLabel { label }))
    }
    #[setter]
    fn set_label(&self, val: Option<PyLabel>) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        g.contour_mut(oi, ci)?.label = val.map(|label| label.label);
        Ok(())
    }

    /// General-purpose storage attached to this contour.
    ///
    /// The returned [`Store`] is a copy; assign it back to persist changes.
    #[getter]
    fn store(&self) -> PyResult<PyStore> {
        let (g, oi, ci) = self.locate()?;
        Ok(PyStore {
            store: g.contour(oi, ci)?.store.clone(),
        })
    }
    #[setter]
    fn set_store(&self, val: PyStore) -> PyResult<()> {
        let (mut g, oi, ci) = self.locate()?;
        g.contour_mut(oi, ci)?.store = val.store;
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
    /// The mesh vertices as an (N, 3) numpy array.
    ///
    /// The array is a fresh copy; assign to this property to replace the
    /// vertices.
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

    /// Number of vertices.
    fn __len__(&self) -> PyResult<usize> {
        let (g, oi, mi) = self.locate()?;
        Ok(g.mesh(oi, mi)?.vert.len())
    }

    /// Coordinates of one vertex as `(x, y, z)`; negative indices count from
    /// the end.
    fn vertex(&self, index: isize) -> PyResult<(f32, f32, f32)> {
        let (g, oi, mi) = self.locate()?;
        let mesh = g.mesh(oi, mi)?;
        let i = index_of(index, mesh.vert.len(), "vertex")?;
        let pt = &mesh.vert[i];
        Ok((pt.x, pt.y, pt.z))
    }

    /// Move one vertex; the index list is untouched.
    fn set_vertex(&self, index: isize, xyz: (f32, f32, f32)) -> PyResult<()> {
        let (mut g, oi, mi) = self.locate()?;
        let mesh = g.mesh_mut(oi, mi)?;
        let i = index_of(index, mesh.vert.len(), "vertex")?;
        mesh.vert[i] = Ipoint {
            x: xyz.0,
            y: xyz.1,
            z: xyz.2,
        };
        Ok(())
    }

    /// Append a vertex; existing index entries keep addressing the same
    /// vertices.
    fn add_vertex(&self, xyz: (f32, f32, f32)) -> PyResult<()> {
        let (mut g, oi, mi) = self.locate()?;
        let mesh = g.mesh_mut(oi, mi)?;
        let vsize = count(mesh.vert.len() + 1, "mesh vertex")?;
        mesh.vert.push(Ipoint {
            x: xyz.0,
            y: xyz.1,
            z: xyz.2,
        });
        mesh.vsize = vsize;
        Ok(())
    }

    /// Insert a vertex before `index`, shifting the index entries that address
    /// the vertices at or after it.
    fn insert_vertex(&self, index: isize, xyz: (f32, f32, f32)) -> PyResult<()> {
        let (mut g, oi, mi) = self.locate()?;
        let mesh = g.mesh_mut(oi, mi)?;
        let vsize = count(mesh.vert.len() + 1, "mesh vertex")?;
        let i = insert_index_of(index, mesh.vert.len(), "vertex")?;
        remap_indices_after_insert(&mut mesh.list, i);
        mesh.vert.insert(
            i,
            Ipoint {
                x: xyz.0,
                y: xyz.1,
                z: xyz.2,
            },
        );
        mesh.vsize = vsize;
        Ok(())
    }

    /// Remove a vertex and return its coordinates.
    ///
    /// Index entries that address the removed vertex are dropped and the rest
    /// are shifted down, so the index list keeps addressing the same vertices.
    fn remove_vertex(&self, index: isize) -> PyResult<(f32, f32, f32)> {
        let (mut g, oi, mi) = self.locate()?;
        let mesh = g.mesh_mut(oi, mi)?;
        let len = mesh.vert.len();
        let i = index_of(index, len, "vertex")?;
        let vsize = count(len - 1, "mesh vertex")?;
        remap_indices_after_remove(&mut mesh.list, i);
        let pt = mesh.vert.remove(i);
        mesh.vsize = vsize;
        Ok((pt.x, pt.y, pt.z))
    }

    /// Drop every vertex and the whole index list.
    fn clear_vertices(&self) -> PyResult<()> {
        let (mut g, oi, mi) = self.locate()?;
        let mesh = g.mesh_mut(oi, mi)?;
        mesh.vert.clear();
        mesh.list.clear();
        mesh.vsize = 0;
        mesh.lsize = 0;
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

    /// General-purpose storage attached to this mesh.
    ///
    /// The returned [`Store`] is a copy; assign it back to persist changes.
    #[getter]
    fn store(&self) -> PyResult<PyStore> {
        let (g, oi, mi) = self.locate()?;
        Ok(PyStore {
            store: g.mesh(oi, mi)?.store.clone(),
        })
    }
    #[setter]
    fn set_store(&self, val: PyStore) -> PyResult<()> {
        let (mut g, oi, mi) = self.locate()?;
        g.mesh_mut(oi, mi)?.store = val.store;
        Ok(())
    }

    fn __repr__(&self) -> PyResult<String> {
        let (g, oi, mi) = self.locate()?;
        let m = g.mesh(oi, mi)?;
        Ok(format!("Mesh(vertices={}, indices={})", m.vsize, m.lsize))
    }
}

// ─── Label ───────────────────────────────────────────────────────────────────

/// One entry of a label list: a name plus the index it refers to.
#[pyclass(name = "LabelItem", from_py_object)]
#[derive(Debug, Clone)]
pub struct PyLabelItem {
    item: IlabelItem,
}

#[pymethods]
impl PyLabelItem {
    #[new]
    fn new(name: String, index: i32) -> Self {
        PyLabelItem {
            item: IlabelItem { name, index },
        }
    }

    #[getter]
    fn name(&self) -> String {
        self.item.name.clone()
    }
    #[setter]
    fn set_name(&mut self, val: String) {
        self.item.name = val;
    }

    #[getter]
    fn index(&self) -> i32 {
        self.item.index
    }
    #[setter]
    fn set_index(&mut self, val: i32) {
        self.item.index = val;
    }

    fn __repr__(&self) -> String {
        format!(
            "LabelItem(name={:?}, index={})",
            self.item.name, self.item.index
        )
    }
}

/// A label list attached to an object or a contour.
#[pyclass(name = "Label", from_py_object)]
#[derive(Debug, Clone, Default)]
pub struct PyLabel {
    label: Ilabel,
}

#[pymethods]
impl PyLabel {
    #[new]
    #[pyo3(signature = (name = None, items = None))]
    fn new(name: Option<String>, items: Option<Vec<PyLabelItem>>) -> Self {
        PyLabel {
            label: Ilabel {
                name,
                items: items
                    .unwrap_or_default()
                    .into_iter()
                    .map(|item| item.item)
                    .collect(),
            },
        }
    }

    /// Optional group name.
    #[getter]
    fn name(&self) -> Option<String> {
        self.label.name.clone()
    }
    #[setter]
    fn set_name(&mut self, val: Option<String>) {
        self.label.name = val;
    }

    #[getter]
    fn items(&self) -> Vec<PyLabelItem> {
        self.label
            .items
            .iter()
            .cloned()
            .map(|item| PyLabelItem { item })
            .collect()
    }
    #[setter]
    fn set_items(&mut self, val: Vec<PyLabelItem>) {
        self.label.items = val.into_iter().map(|item| item.item).collect();
    }

    fn __len__(&self) -> usize {
        self.label.items.len()
    }

    /// Append a label item.
    fn add_item(&mut self, name: String, index: i32) {
        self.label.items.push(IlabelItem { name, index });
    }

    /// Remove a label item and return it.
    fn remove_item(&mut self, index: isize) -> PyResult<PyLabelItem> {
        let i = index_of(index, self.label.items.len(), "label item")?;
        Ok(PyLabelItem {
            item: self.label.items.remove(i),
        })
    }

    fn __repr__(&self) -> String {
        let name = self
            .label
            .name
            .as_deref()
            .map_or_else(|| "None".to_string(), |name| format!("{name:?}"));
        format!("Label(name={name}, items={})", self.label.items.len())
    }
}

// ─── Store ───────────────────────────────────────────────────────────────────

/// One record of the IMOD general-purpose storage.
///
/// The value is a union of an int and a float over the same four bytes;
/// assigning either view keeps the other in step.
#[pyclass(name = "StoreItem", from_py_object)]
#[derive(Debug, Clone)]
pub struct PyStoreItem {
    item: IstoreItem,
}

#[pymethods]
impl PyStoreItem {
    /// Build a record whose value is a float.
    #[new]
    fn new(kind: u16, flags: u16, index: i32, value: f32) -> Self {
        PyStoreItem {
            item: IstoreItem::float(kind, flags, index, value),
        }
    }

    /// Build a record whose value is an int.
    #[staticmethod]
    fn int(kind: u16, flags: u16, index: i32, value: i32) -> Self {
        PyStoreItem {
            item: IstoreItem::int(kind, flags, index, value),
        }
    }

    #[getter]
    fn kind(&self) -> u16 {
        self.item.kind
    }
    #[setter]
    fn set_kind(&mut self, val: u16) {
        self.item.kind = val;
    }

    #[getter]
    fn flags(&self) -> u16 {
        self.item.flags
    }
    #[setter]
    fn set_flags(&mut self, val: u16) {
        self.item.flags = val;
    }

    #[getter]
    fn index(&self) -> i32 {
        self.item.index
    }
    #[setter]
    fn set_index(&mut self, val: i32) {
        self.item.index = val;
    }

    /// The value read as a float.
    #[getter]
    fn value(&self) -> f32 {
        self.item.value_f
    }
    #[setter]
    fn set_value(&mut self, val: f32) {
        self.item = IstoreItem::float(self.item.kind, self.item.flags, self.item.index, val);
    }

    /// The value read as an int.
    #[getter]
    fn value_int(&self) -> i32 {
        self.item.value_i
    }
    #[setter]
    fn set_value_int(&mut self, val: i32) {
        self.item = IstoreItem::int(self.item.kind, self.item.flags, self.item.index, val);
    }

    fn __repr__(&self) -> String {
        format!(
            "StoreItem(kind={}, flags={}, index={}, value={}, value_int={})",
            self.item.kind, self.item.flags, self.item.index, self.item.value_f, self.item.value_i
        )
    }
}

/// General-purpose storage attached to a model, object, contour, or mesh.
#[pyclass(name = "Store", from_py_object)]
#[derive(Debug, Clone, Default)]
pub struct PyStore {
    store: Istore,
}

#[pymethods]
impl PyStore {
    #[new]
    #[pyo3(signature = (items = None))]
    fn new(items: Option<Vec<PyStoreItem>>) -> Self {
        PyStore {
            store: Istore {
                items: items
                    .unwrap_or_default()
                    .into_iter()
                    .map(|item| item.item)
                    .collect(),
            },
        }
    }

    #[getter]
    fn items(&self) -> Vec<PyStoreItem> {
        self.store
            .items
            .iter()
            .cloned()
            .map(|item| PyStoreItem { item })
            .collect()
    }
    #[setter]
    fn set_items(&mut self, val: Vec<PyStoreItem>) {
        self.store.items = val.into_iter().map(|item| item.item).collect();
    }

    fn __len__(&self) -> usize {
        self.store.items.len()
    }

    /// Append a general float value at `index`.
    fn add_float(&mut self, index: i32, value: f32) {
        self.store.add_float(index, value);
    }

    /// Append a general int value at `index`.
    fn add_int(&mut self, index: i32, value: i32) {
        self.store.add_int(index, value);
    }

    /// Remove a record and return it.
    fn remove_item(&mut self, index: isize) -> PyResult<PyStoreItem> {
        let i = index_of(index, self.store.items.len(), "store item")?;
        Ok(PyStoreItem {
            item: self.store.items.remove(i),
        })
    }

    /// Drop every record.
    fn clear(&mut self) {
        self.store.items.clear();
    }

    fn __repr__(&self) -> String {
        format!("Store(items={})", self.store.items.len())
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
    m.add_class::<PyLabel>()?;
    m.add_class::<PyLabelItem>()?;
    m.add_class::<PyStore>()?;
    m.add_class::<PyStoreItem>()?;

    m.add_function(wrap_pyfunction!(load_py, m)?)?;

    Ok(())
}

#[pyfunction(name = "load")]
fn load_py(path: &str) -> PyResult<PyModel> {
    PyModel::load(path)
}
