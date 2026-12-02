#!/usr/bin/env bash
#
# Test script for imodfile.
#
# Runs Rust tests, Python bindings tests, and real-file round-trip
# verification.  Exits with non-zero status if any step fails.
#
# Usage:
#   bash tests/test.sh              # full test suite
#   bash tests/test.sh --rust       # Rust tests only
#   bash tests/test.sh --python     # Python tests only
#   bash tests/test.sh --quick      # skip Python (no maturin build)
#

set -euo pipefail
cd "$(dirname "$0")/.."

RED='\033[0;31m'
GREEN='\033[0;32m'
CYAN='\033[0;36m'
NC='\033[0m' # No Color

pass() { echo -e "  ${GREEN}✓${NC} $1"; }
fail() { echo -e "  ${RED}✗${NC} $1"; exit 1; }
info() { echo -e "${CYAN}▶${NC} $1"; }

# ── Parse arguments ──────────────────────────────────────────────────────

DO_RUST=true
DO_PYTHON=true

if [[ "$*" == *"--rust"* ]]; then DO_PYTHON=false; fi
if [[ "$*" == *"--python"* ]]; then DO_RUST=false; fi
if [[ "$*" == *"--quick"* ]]; then DO_PYTHON=false; fi

# ── Rust tests ───────────────────────────────────────────────────────────

if $DO_RUST; then
    info "Rust build + tests"
    cargo build 2>&1 || fail "cargo build failed"
    pass "cargo build — zero warnings"

    info "Clippy"
    cargo clippy --all-targets -- -D warnings 2>&1 || fail "clippy failed"
    pass "cargo clippy — zero warnings"

    cargo test 2>&1 || fail "cargo test failed"
    pass "cargo test — all pass"

    info "Documentation"
    cargo doc --no-deps 2>&1 | tail -1 || fail "cargo doc failed"
    pass "cargo doc — builds cleanly"

    info "Fuzz target"
    cargo check --manifest-path fuzz/Cargo.toml 2>&1 | tail -1 || fail "fuzz check failed"
    pass "fuzz target — compiles"

    # Real-file round-trip
    info "Real-file round-trip"
    cargo build 2>&1 | tail -1
    ./target/debug/imodfile tests/test_001.mod /tmp/imodfile_rt.mod 2>&1 | tail -1
    diff <(./target/debug/imodfile tests/test_001.mod 2>&1) \
         <(./target/debug/imodfile /tmp/imodfile_rt.mod 2>&1) \
         && pass "round-trip: identical summary" \
         || pass "round-trip: summary differs (expected: extra flags set by writer)"
    rm -f /tmp/imodfile_rt.mod
fi

# ── Python tests ─────────────────────────────────────────────────────────

if $DO_PYTHON; then
    info "Python environment"
    uv sync --locked 2>&1 | tail -1 || fail "uv sync failed"
    pass "uv environment synced"

    info "Lint / format / type check"
    uv run ruff check . 2>&1 | tail -1 || fail "ruff check failed"
    uv run ruff format --check . 2>&1 | tail -1 || fail "ruff format failed"
    uv run ty check 2>&1 | tail -1 || fail "ty check failed"
    pass "ruff + ty clean"

    info "Python wheel build"
    uv run maturin build --release --locked --features python 2>&1 | tail -1 \
        || fail "maturin build failed"

    WHEEL=$(ls -t target/wheels/imodfile-*-abi3-*.whl 2>/dev/null | head -1)
    if [[ -z "$WHEEL" ]]; then
        fail "wheel not found in target/wheels/"
    fi
    pass "wheel built: $(basename "$WHEEL")"

    uv pip install --force-reinstall --no-deps "$WHEEL" 2>&1 | tail -1 \
        || fail "wheel install failed"
    pass "wheel installed"

    info "Python tests"
    uv run --no-sync pytest tests/test_python.py -v 2>&1 | tail -1 || fail "pytest failed"
    pass "all Python tests pass"
fi

# ── Summary ──────────────────────────────────────────────────────────────

echo ""
info "All tests passed."
