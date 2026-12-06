"""Tests for imodfile Python bindings.

Requires: pytest, numpy
Run with: python -m pytest tests/test_python.py -v
"""

import importlib.util
import os

import numpy as np
import pytest

# Prefer the installed wheel (what PyPI users get); fall back to a locally
# built shared object for development without installing.
try:
    import imodfile
except ImportError:
    _so_paths = [
        # typical maturin build locations
        "target/release/libimodfile.so",
        "target/debug/libimodfile.so",
    ]

    _mod = None
    for _p in _so_paths:
        if os.path.exists(_p):
            _spec = importlib.util.spec_from_file_location("imodfile", _p)
            if _spec is not None and _spec.loader is not None:
                _mod = importlib.util.module_from_spec(_spec)
                _spec.loader.exec_module(_mod)
                break

    if _mod is None:
        raise ImportError(
            "imodfile not found. Build with: "
            "maturin build --release --features python && "
            "pip install target/wheels/imodfile-*.whl"
        ) from None
    imodfile = _mod


# ── helpers ──────────────────────────────────────────────────────────────

_MODEL_PATH = os.path.join(os.path.dirname(__file__), "test_001.mod")


def _load_test_model():
    assert os.path.exists(_MODEL_PATH), f"test file not found: {_MODEL_PATH}"
    return imodfile.load(_MODEL_PATH)


# ── tests ────────────────────────────────────────────────────────────────


def test_load_model():
    """Load a real IMOD file and check top-level metadata."""
    model = _load_test_model()
    assert model.name == "IMOD-NewModel"
    assert model.image_size == (1022, 1440, 750)
    assert abs(model.pixel_size - 0.868) < 0.001
    assert len(model) == 1  # __len__ → number of objects
    assert len(model.objects) == 1


def test_read_objects():
    """Read objects and their contours."""
    model = _load_test_model()
    obj = model.objects[0]

    assert obj.name == ""
    assert obj.color == (0.0, 1.0, 0.0)  # green
    assert obj.flags == 0x18040000
    assert len(obj) == 7  # 7 contours

    # Check all contours
    for i, cont in enumerate(obj.contours):
        pts = cont.points
        assert pts.shape == (2, 3), f"contour {i}: expected (2,3), got {pts.shape}"
        assert pts.dtype == np.float32
        assert cont.psize == 2
        assert cont.surface == 0
        assert cont.time == 1
        assert cont.flags == 0x10


def test_contour_points_values():
    """Verify specific point coordinates."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]
    pts = cont.points

    assert abs(pts[0, 0] - 632.3413) < 0.01
    assert abs(pts[0, 1] - 442.1411) < 0.01
    assert abs(pts[0, 2] - 404.1057) < 0.01
    assert abs(pts[1, 0] - 649.4098) < 0.01
    assert abs(pts[1, 1] - 558.5669) < 0.01
    assert abs(pts[1, 2] - 420.9811) < 0.01


def test_all_points():
    """model.points() returns all points concatenated."""
    model = _load_test_model()
    all_pts = model.points()
    assert all_pts.shape == (14, 3)  # 7 contours × 2 points
    assert all_pts.dtype == np.float32

    # First point matches first contour
    first_cont = model.objects[0].contours[0].points
    np.testing.assert_array_almost_equal(all_pts[0], first_cont[0])


def test_create_object():
    """Create a new object, modify it, read back."""
    model = _load_test_model()
    n_before = len(model)

    obj = model.add_object()
    obj.name = "test"
    obj.color = (1.0, 0.0, 0.0)  # red
    obj.flags = 0x100  # off

    assert obj.name == "test"
    assert obj.color == (1.0, 0.0, 0.0)
    assert obj.flags == 0x100
    assert len(model) == n_before + 1


def test_create_contour():
    """Create contour with numpy points."""
    model = _load_test_model()
    obj = model.add_object()

    cont = obj.add_contour()
    cont.points = np.array([[0, 0, 0], [1, 0, 0], [1, 1, 0]], dtype=np.float32)
    cont.surface = 1
    cont.time = 2
    cont.flags = 0x10

    assert cont.psize == 3
    assert cont.surface == 1
    assert cont.time == 2
    assert cont.flags == 0x10
    np.testing.assert_array_almost_equal(cont.points[0], [0, 0, 0])
    np.testing.assert_array_almost_equal(cont.points[2], [1, 1, 0])


def test_create_mesh():
    """Create mesh with vertices and indices."""
    model = _load_test_model()
    obj = model.add_object()

    mesh = obj.add_mesh()
    mesh.vertices = np.array(
        [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]], dtype=np.float32
    )
    mesh.indices = [-23, 0, 0, 1, 0, 2, 0, -22]

    assert mesh.vertices.shape == (4, 3)
    assert len(mesh.indices) == 8
    assert mesh.indices[0] == -23
    np.testing.assert_array_almost_equal(mesh.vertices[0], [0, 0, 0])


def test_modify_contour_points():
    """Modify an existing contour's points."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]

    cont.points = np.array([[100, 200, 300], [400, 500, 600]], dtype=np.float32)
    assert cont.psize == 2
    np.testing.assert_array_almost_equal(cont.points[0], [100, 200, 300])
    np.testing.assert_array_almost_equal(cont.points[1], [400, 500, 600])


def test_remove_contour():
    """Remove a contour by index."""
    model = _load_test_model()
    obj = model.objects[0]
    n_before = len(obj)

    obj.remove_contour(0)
    assert len(obj) == n_before - 1

    # First contour is now the old second one
    assert abs(obj.contours[0].points[0, 0] - 431.695) < 0.01


def test_remove_object():
    """Remove an object by index."""
    model = _load_test_model()
    model.add_object()
    n_before = len(model)

    model.remove_object(1)
    assert len(model) == n_before - 1


def test_save_and_reload(tmp_path):
    """Save model to binary file and reload."""
    model = _load_test_model()

    # Add content to verify it persists
    obj = model.add_object()
    obj.name = "persist_test"
    cont = obj.add_contour()
    cont.points = np.array([[42, 43, 44]], dtype=np.float32)

    path = str(tmp_path / "test_save.mod")
    model.save(path)

    model2 = imodfile.load(path)
    assert len(model2) == 2
    assert model2.objects[1].name == "persist_test"
    assert model2.objects[1].contours[0].psize == 1
    np.testing.assert_array_almost_equal(
        model2.objects[1].contours[0].points[0], [42, 43, 44]
    )


def test_save_ascii(tmp_path):
    """Save to ASCII (.txt) and re-load."""
    model = _load_test_model()
    path = str(tmp_path / "test_ascii.txt")
    model.save(path)

    with open(path) as f:
        content = f.read()
    assert content.startswith("# imod ascii file version 2.0")
    assert "imod 1" in content
    assert "contour 0 0 2" in content

    # Re-load ASCII file
    model2 = imodfile.load(path)
    assert len(model2) == 1
    assert len(model2.objects[0]) == 7


def test_save_points(tmp_path):
    """save_points writes correct text format."""
    model = _load_test_model()
    path = str(tmp_path / "points.txt")
    model.save_points(path)

    with open(path) as f:
        lines = f.read().strip().split("\n")

    # 7 contours × 2 points = 14 coordinate lines + 6 blank-line separators
    coord_lines = [line for line in lines if line.strip()]
    assert len(coord_lines) == 14, (
        f"expected 14 coordinate lines, got {len(coord_lines)}"
    )


def test_repr():
    """__repr__ returns meaningful strings."""
    model = _load_test_model()
    assert "Model" in repr(model)

    obj = model.objects[0]
    assert "Object" in repr(obj)

    cont = obj.contours[0]
    assert "Contour" in repr(cont)

    mesh = obj.add_mesh()
    assert "Mesh" in repr(mesh)


def test_invalid_points_shape():
    """Setting points to wrong shape raises ValueError."""
    model = _load_test_model()
    cont = model.objects[0].add_contour()

    with pytest.raises((ValueError, TypeError)):
        cont.points = np.array([1, 2, 3], dtype=np.float32)  # 1D, not (N,3)


def test_version():
    """__version__ is exposed and non-empty."""
    assert isinstance(imodfile.__version__, str)
    assert imodfile.__version__


def test_missing_file():
    """Loading a nonexistent path raises FileNotFoundError."""
    with pytest.raises(FileNotFoundError):
        imodfile.load("/nonexistent/path/to/model.mod")


def test_invalid_model_file(tmp_path):
    """Loading a non-IMOD file raises ValueError."""
    path = tmp_path / "not_a_model.mod"
    path.write_text("this is not an IMOD model")
    with pytest.raises(ValueError):
        imodfile.load(str(path))


def test_stale_object_handle():
    """A removed object's handle raises IndexError instead of crashing."""
    model = _load_test_model()
    obj = model.objects[0]
    model.remove_object(0)
    with pytest.raises(IndexError):
        _ = obj.name


def test_stale_contour_handle():
    """A removed contour's handle raises IndexError instead of crashing."""
    model = _load_test_model()
    obj = model.objects[0]
    cont = obj.contours[-1]
    obj.remove_contour(len(obj) - 1)
    with pytest.raises(IndexError):
        _ = cont.points


def test_object_handle_tracks_its_own_object():
    """Removing one object must not retarget another object's handle."""
    model = _load_test_model()
    first = model.add_object()
    first.name = "first"
    second = model.add_object()
    second.name = "second"

    model.remove_object(1)  # drops "first"

    with pytest.raises(IndexError):
        _ = first.name
    assert second.name == "second"


def test_contour_handle_tracks_its_own_contour():
    """Removing an earlier contour must not retarget a later handle."""
    model = _load_test_model()
    obj = model.objects[0]
    last = obj.contours[-1]
    before = last.points.copy()

    obj.remove_contour(0)

    np.testing.assert_array_almost_equal(last.points, before)


# ── point-level CRUD ─────────────────────────────────────────────────────


def test_contour_len_and_point():
    """len(contour) counts points and point() reads one, negatives included."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]

    assert len(cont) == 2
    assert cont.point(0)[0] == pytest.approx(632.3413, abs=0.01)
    assert cont.point(-1) == cont.point(1)

    with pytest.raises(IndexError):
        cont.point(2)
    with pytest.raises(IndexError):
        cont.point(-3)


def test_contour_point_crud():
    """Add, insert, update, remove, and clear individual points."""
    model = _load_test_model()
    cont = model.objects[0].add_contour()

    cont.add_point((1.0, 2.0, 3.0))
    cont.add_point((4.0, 5.0, 6.0))
    assert len(cont) == 2
    assert cont.psize == 2

    cont.insert_point(0, (0.0, 0.0, 0.0))
    assert cont.point(0) == (0.0, 0.0, 0.0)
    assert len(cont) == 3

    cont.set_point(-1, (7.0, 7.0, 7.0))
    assert cont.point(2) == (7.0, 7.0, 7.0)

    assert cont.remove_point(0) == (0.0, 0.0, 0.0)
    assert len(cont) == 2
    assert cont.psize == 2

    cont.clear_points()
    assert len(cont) == 0
    assert cont.points.shape == (0, 3)
    assert cont.psize == 0

    with pytest.raises(IndexError):
        cont.insert_point(1, (0.0, 0.0, 0.0))


def test_points_are_copies():
    """Arrays handed out by the getters are copies of the model."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]
    original = cont.point(0)

    arr = cont.points
    arr[0, 0] = -1.0

    assert cont.point(0) == original


def test_contour_sizes_follow_points():
    """Per-point sizes stay in step with point insertions and removals."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]
    assert cont.sizes is None

    cont.sizes = [1.5, 2.5]
    assert cont.sizes == [1.5, 2.5]

    cont.add_point((0.0, 0.0, 0.0))
    assert cont.sizes == [1.5, 2.5, -1.0]

    cont.insert_point(0, (1.0, 1.0, 1.0))
    assert cont.sizes == [-1.0, 1.5, 2.5, -1.0]

    cont.remove_point(0)
    assert cont.sizes == [1.5, 2.5, -1.0]

    cont.set_point(0, (9.0, 9.0, 9.0))
    assert cont.sizes == [1.5, 2.5, -1.0]  # moving a point keeps its size

    cont.clear_points()
    assert cont.sizes is None


def test_contour_sizes_length_is_validated():
    """A size list must hold one value per point."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]

    with pytest.raises(ValueError):
        cont.sizes = [1.0]

    cont.sizes = None
    assert cont.sizes is None


def test_points_setter_keeps_matching_sizes():
    """Replacing points keeps sizes only when the length still matches."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]
    cont.sizes = [1.0, 2.0]

    cont.points = np.array([[1, 2, 3], [4, 5, 6]], dtype=np.float32)
    assert cont.sizes == [1.0, 2.0]

    cont.points = np.array([[1, 2, 3]], dtype=np.float32)
    assert cont.sizes is None


def test_sizes_survive_save_and_reload(tmp_path):
    """Per-point sizes round-trip through the binary format."""
    model = _load_test_model()
    cont = model.objects[0].contours[0]
    cont.sizes = [3.0, 4.0]

    path = str(tmp_path / "sizes.mod")
    model.save(path)

    reloaded = imodfile.load(path)
    assert reloaded.objects[0].contours[0].sizes == [3.0, 4.0]


def test_object_contour_points():
    """contour_points() keeps the contour each point belongs to."""
    model = _load_test_model()
    obj = model.objects[0]

    per_contour = obj.contour_points()
    assert len(per_contour) == len(obj.contours)
    for arr, cont in zip(per_contour, obj.contours):
        np.testing.assert_array_almost_equal(arr, cont.points)

    flat = obj.points()
    assert flat.shape[0] == sum(arr.shape[0] for arr in per_contour)


# ── mesh CRUD ────────────────────────────────────────────────────────────


def test_remove_mesh():
    """Meshes can be added and removed, and stale handles raise."""
    model = _load_test_model()
    obj = model.objects[0]
    assert len(obj.meshes) == 0

    first = obj.add_mesh()
    second = obj.add_mesh()
    first.vertices = np.array([[0, 0, 0]], dtype=np.float32)
    second.vertices = np.array([[1, 1, 1]], dtype=np.float32)
    assert len(obj.meshes) == 2

    obj.remove_mesh(0)

    assert len(obj.meshes) == 1
    np.testing.assert_array_almost_equal(obj.meshes[0].vertices, [[1, 1, 1]])
    with pytest.raises(IndexError):
        _ = first.vertices

    with pytest.raises(IndexError):
        obj.remove_mesh(5)


def test_mesh_vertex_crud():
    """Vertices can be read, added, inserted, moved, and removed."""
    model = _load_test_model()
    mesh = model.objects[0].add_mesh()
    mesh.vertices = np.array([[0, 0, 0], [1, 0, 0], [0, 1, 0]], dtype=np.float32)
    mesh.indices = [0, 1, 2, -1]

    assert len(mesh) == 3
    assert mesh.vertex(1) == (1.0, 0.0, 0.0)

    mesh.set_vertex(1, (2.0, 0.0, 0.0))
    assert mesh.vertex(1) == (2.0, 0.0, 0.0)
    assert mesh.indices == [0, 1, 2, -1]

    mesh.add_vertex((5.0, 5.0, 5.0))
    assert len(mesh) == 4
    assert mesh.indices == [0, 1, 2, -1]

    # Inserting shifts the index entries so they address the same vertices.
    mesh.insert_vertex(0, (9.0, 9.0, 9.0))
    assert mesh.indices == [1, 2, 3, -1]
    assert mesh.vertex(1) == (0.0, 0.0, 0.0)

    # Removing drops the entries of that vertex and shifts the rest down.
    assert mesh.remove_vertex(0) == (9.0, 9.0, 9.0)
    assert mesh.indices == [0, 1, 2, -1]
    assert len(mesh) == 4

    mesh.clear_vertices()
    assert len(mesh) == 0
    assert mesh.indices == []

    with pytest.raises(IndexError):
        mesh.vertex(0)


# ── labels and stores ────────────────────────────────────────────────────


def test_label_roundtrip(tmp_path):
    """Object and contour labels round-trip through the binary format."""
    model = _load_test_model()
    obj = model.objects[0]
    cont = obj.contours[0]

    label = imodfile.Label("group", [imodfile.LabelItem("p0", 0)])
    label.add_item("p1", 1)
    assert len(label) == 2
    assert label.name == "group"
    cont.label = label
    obj.label = imodfile.Label(None, [imodfile.LabelItem("o", 3)])

    assert [item.name for item in cont.label.items] == ["p0", "p1"]
    assert cont.label.items[1].index == 1

    path = str(tmp_path / "labels.mod")
    model.save(path)
    reloaded = imodfile.load(path)

    rcont = reloaded.objects[0].contours[0]
    assert rcont.label.name == "group"
    assert [(i.name, i.index) for i in rcont.label.items] == [("p0", 0), ("p1", 1)]
    assert reloaded.objects[0].label.name is None
    assert reloaded.objects[0].label.items[0].name == "o"

    removed = label.remove_item(0)
    assert removed.name == "p0"
    assert len(label) == 1

    cont.label = None
    assert cont.label is None


def test_store_roundtrip(tmp_path):
    """General storage round-trips at every level."""
    model = _load_test_model()
    obj = model.objects[0]
    cont = obj.contours[0]
    mesh = obj.add_mesh()

    model.store = imodfile.Store([imodfile.StoreItem(11, 0, 5, 1.25)])
    obj.store = imodfile.Store([imodfile.StoreItem.int(10, 0, 2, 9)])
    cont.store = imodfile.Store([imodfile.StoreItem(10, 4, 1, 2.5)])
    mesh.store = imodfile.Store([imodfile.StoreItem(10, 4, 0, 8.5)])

    assert len(model.store) == 1
    assert model.store.items[0].value == pytest.approx(1.25)
    assert obj.store.items[0].value_int == 9

    path = str(tmp_path / "stores.mod")
    model.save(path)
    reloaded = imodfile.load(path)

    assert reloaded.store.items[0].value == pytest.approx(1.25)
    assert reloaded.objects[0].store.items[0].value_int == 9
    assert reloaded.objects[0].contours[0].store.items[0].value == pytest.approx(2.5)
    assert reloaded.objects[0].meshes[0].store.items[0].value == pytest.approx(8.5)


def test_store_item_value_views_stay_in_step():
    """The int and float views of a store value are the same four bytes."""
    item = imodfile.StoreItem(10, 4, 1, 2.5)
    assert item.value == pytest.approx(2.5)

    item.value_int = 7
    assert item.value_int == 7

    item.value = 1.5
    assert item.value == pytest.approx(1.5)

    store = imodfile.Store()
    store.add_float(1, 1.5)
    store.add_int(2, 3)
    assert len(store) == 2
    assert store.items[1].value_int == 3

    assert store.remove_item(0).index == 1
    store.clear()
    assert len(store) == 0
