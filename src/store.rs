//! General-purpose storage (Istore).
//!
//! This module provides convenience functions for working with the `Istore`
//! type that is defined in `model.rs`.

pub use crate::model::{Istore, IstoreItem};

/// Store type for a general floating-point value (IMOD type 10).
pub const STORE_TYPE_GENERAL_VALUE: u16 = 10;

/// Flag bits 0–1: the `index` union holds an int (the only encoding IMOD uses).
pub const STORE_FLAG_INDEX_INT: u16 = 0;

/// Flag bits 2–3: the `value` union holds an int.
pub const STORE_FLAG_VALUE_INT: u16 = 0;

/// Flag bits 2–3: the `value` union holds a float.
pub const STORE_FLAG_VALUE_FLOAT: u16 = 1 << 2;

impl Istore {
    /// Add a floating-point value at the given index.
    pub fn add_float(&mut self, index: i32, value: f32) {
        self.items.push(IstoreItem::float(
            STORE_TYPE_GENERAL_VALUE,
            STORE_FLAG_INDEX_INT | STORE_FLAG_VALUE_FLOAT,
            index,
            value,
        ));
    }

    /// Add an integer value at the given index.
    ///
    /// IMOD has no dedicated "general integer" store type, so the value union
    /// is flagged as an int under the general-value type.
    pub fn add_int(&mut self, index: i32, value: i32) {
        self.items.push(IstoreItem::int(
            STORE_TYPE_GENERAL_VALUE,
            STORE_FLAG_INDEX_INT | STORE_FLAG_VALUE_INT,
            index,
            value,
        ));
    }

    /// Number of items in the store.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` if the store is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
