//! A shape's tables: the hash of its key table, and the transitions one step from it.

use super::Shape;
use std::collections::HashMap;

/// The hash of a shape's key table: an atom is a small integer the table is the only reader of,
/// so one multiplication spreads it (the default hasher's defence against chosen keys costs
/// more than the lookup it guards).
#[derive(Default, Clone, Copy)]
pub(crate) struct AtomHash;

pub(crate) struct AtomHasher(u64);

impl core::hash::BuildHasher for AtomHash {
    type Hasher = AtomHasher;
    fn build_hasher(&self) -> AtomHasher {
        AtomHasher(0)
    }
}

impl core::hash::Hasher for AtomHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn write_u64(&mut self, n: u64) {
        let h = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ h >> 32;
    }
    fn write_u32(&mut self, n: u32) {
        // The table takes its index from the low bits and its tag from the top seven.
        let h = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ h >> 32;
    }
}

/// The shapes one step from a shape, by `transition_key`: a list while they are few (an object
/// built the same way every time has one), a table once a shape is the start of many layouts
/// (the empty shape of objects filled under computed keys).
#[derive(Default)]
pub(super) struct Transitions {
    list: Vec<(u64, *mut Shape)>,
    table: Option<HashMap<u64, *mut Shape, AtomHash>>,
}

impl Transitions {
    #[inline]
    pub(super) fn get(&self, key: u64) -> Option<*mut Shape> {
        match &self.table {
            Some(t) => t.get(&key).copied(),
            None => self.list.iter().find(|(k, _)| *k == key).map(|(_, s)| *s),
        }
    }

    /// Every shape one step away.
    pub(super) fn all(&self) -> Vec<*mut Shape> {
        match &self.table {
            Some(t) => t.values().copied().collect(),
            None => self.list.iter().map(|(_, s)| *s).collect(),
        }
    }

    pub(super) fn insert(&mut self, key: u64, s: *mut Shape) {
        if let Some(t) = &mut self.table {
            t.insert(key, s);
            return;
        }
        self.list.push((key, s));
        if self.list.len() > super::LINEAR_LIMIT {
            self.table = Some(self.list.drain(..).collect());
        }
    }
}

