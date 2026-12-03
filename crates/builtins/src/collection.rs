//! The table of a `Map` or a `Set`: its entries in the order they were added, found by key under
//! SameValueZero (NaN is NaN, -0 is 0, strings by their units, objects and symbols by identity).
//!
//! ```text
//! entries  Vec<Entry>   in insertion order; a deleted entry stays as a hole (no key), which
//!                       every walk passes over
//! index    Vec<u64>     open addressing with linear probing, at most half full: 0 for a free
//!                       slot, else the key's hash (32 bits) above its entry's position + 1
//! cursors  the walks in progress (an iterator, a `forEach`, a `Set` method's loop): each holds
//!          its position in `entries` as an `Rc<Cell<usize>>`, the table a `Weak` of it
//! ```
//!
//! The hash is the VM's (`Handle::same_value_zero_hash`), the equality `Handle::same_value_zero`;
//! a key is -0 made +0 when it is added, as JS has it. A delete takes the key out of the index
//! (backward shift: no tombstones) and leaves a hole in `entries`, so that the walks in progress
//! keep their positions: a walk sees an entry added after it started (it is appended), does not
//! see one deleted before it got there, and is not confused by the deletion of the entry it
//! returned last. The table knows where its first live entry is (`head`), so a walk starts past
//! the holes that deleting the first entry again and again leaves (an LRU cache's eviction).
//!
//! **Compaction** squeezes the holes out once they are at least half of `entries` (and more than
//! a few), so a table used as a queue stays as long as what it holds. It moves entries, which
//! would move them under a walk in progress, so it moves every live walk too: a cursor at `p`
//! goes to the number of live entries before `p`, which is where the first entry it had yet to
//! visit lands. A walk that has ended (its iterator freed) has dropped its `Rc`, and its `Weak`
//! is pruned. `clear` drops every entry and moves every cursor to 0, so a walk in progress goes
//! on with what is added after it, as JS's walk over the emptied list does. Nothing here drops a
//! handle the caller could need, and nothing runs JS: the methods are called inside
//! `Cx::with_data`, and what they remove (a value replaced, an entry deleted, the entries cleared)
//! is returned for the caller to release after the borrow.

use crate::message_text;
use tsundere_core::native::{Cx, Handle, Throw};
use std::cell::Cell;
use std::rc::{Rc, Weak};

// ---------------------------------------------------------------------------------------------
// Steps the collections share (`Map`, `Set`, `WeakMap`, `WeakSet`)

/// The TypeError of a method called on something that is not its kind of object (V8's message:
/// "Method Map.prototype.get called on incompatible receiver #<Object>").
pub(crate) fn incompatible(cx: &mut Cx, method: &str, this: &Handle) -> Throw {
    match message_text(cx, this) {
        Ok(text) => cx.type_error(&format!("Method {method} called on incompatible receiver {text}")),
        Err(t) => t,
    }
}

/// What a constructor given an iterable adds through: the new collection's `name` property (its
/// `set` or `add`, which a subclass can override), a TypeError unless it is callable.
pub(crate) fn adder(cx: &mut Cx, o: &Handle, name: &str, class: &str) -> Result<Handle, Throw> {
    let f = cx.get(o, name)?;
    if f.is_callable() {
        return Ok(f);
    }
    let text = message_text(cx, &f)?;
    Err(cx.type_error(&format!("'{text}' returned for property '{name}' of object '#<{class}>' is not a function")))
}

// ---------------------------------------------------------------------------------------------
// The table

/// An entry of the table: a hole when `key` is `None` (its value is undefined then).
pub(crate) struct Entry {
    pub key: Option<Handle>,
    pub value: Handle,
}

impl Entry {
    const HOLE: Entry = Entry { key: None, value: Handle::undefined() };
}

/// The table has as many entries as an index slot can name.
pub(crate) struct Full;

/// The most entries `entries` holds: the position + 1 of each fits the low half of an index slot.
const MAX_ENTRIES: usize = u32::MAX as usize - 1;
/// The index's first size, and the fewest holes worth a compaction.
const MIN_SLOTS: usize = 8;
const MIN_HOLES: usize = 16;

pub(crate) struct Table {
    entries: Vec<Entry>,
    index: Vec<u64>,
    live: usize,
    /// Every entry before this one is a hole: a walk starts its search here. Deleting the first
    /// entry again and again (a queue, an LRU cache evicting `keys().next().value`) then costs
    /// each walk nothing for the holes before it.
    head: usize,
    cursors: Vec<Weak<Cell<usize>>>,
}

impl Table {
    /// Every key and value the table holds, for the collector (`Trace`).
    pub(crate) fn trace(&self, visit: &mut dyn FnMut(&Handle)) {
        for e in &self.entries {
            if let Some(k) = &e.key {
                visit(k);
            }
            visit(&e.value);
        }
    }
}

/// The 32 bits of a key's hash the index keeps (and places it by).
#[inline(always)]
fn hash_of(key: &Handle) -> u32 {
    key.same_value_zero_hash() as u32
}

/// An index slot for the entry at `pos` whose key hashes to `h`.
#[inline(always)]
fn slot(h: u32, pos: usize) -> u64 {
    (h as u64) << 32 | (pos as u64 + 1)
}

/// The entry an occupied index slot names.
#[inline(always)]
fn entry_of(s: u64) -> usize {
    (s as u32 - 1) as usize
}

/// A key as the table keeps it: -0 is +0 (the spec's step before every add).
pub(crate) fn canonical(key: Handle) -> Handle {
    if key.as_f64() == Some(0.0) { Handle::int(0) } else { key }
}

impl Table {
    pub fn new() -> Table {
        Table { entries: Vec::new(), index: Vec::new(), live: 0, head: 0, cursors: Vec::new() }
    }

    /// The number of entries (holes not counted): `size`.
    pub fn len(&self) -> usize {
        self.live
    }

    /// The index slot that names the entry of `key`.
    #[inline]
    fn find(&self, key: &Handle, h: u32) -> Option<usize> {
        if self.index.is_empty() {
            return None;
        }
        let mask = self.index.len() - 1;
        let mut i = h as usize & mask;
        loop {
            let s = self.index[i];
            if s == 0 {
                return None;
            }
            if (s >> 32) as u32 == h && self.entries[entry_of(s)].key.as_ref().is_some_and(|k| k.same_value_zero(key)) {
                return Some(i);
            }
            i = (i + 1) & mask;
        }
    }

    /// The value of `key`, if the table has it.
    #[inline]
    pub fn get(&self, key: &Handle) -> Option<&Handle> {
        self.find(key, hash_of(key)).map(|i| &self.entries[entry_of(self.index[i])].value)
    }

    #[inline]
    pub fn has(&self, key: &Handle) -> bool {
        self.find(key, hash_of(key)).is_some()
    }

    /// Sets the value of `key`, appending an entry when the table does not have it: the value
    /// it replaces, for the caller to release.
    pub fn set(&mut self, key: Handle, value: Handle) -> Result<Option<Handle>, Full> {
        let key = canonical(key);
        let h = hash_of(&key);
        if let Some(i) = self.find(&key, h) {
            let e = &mut self.entries[entry_of(self.index[i])];
            return Ok(Some(core::mem::replace(&mut e.value, value)));
        }
        if self.entries.len() >= MAX_ENTRIES {
            if self.entries.len() - self.live == 0 {
                return Err(Full);
            }
            self.compact();
        }
        if (self.live + 1) * 2 > self.index.len() {
            self.resize((self.index.len() * 2).max(MIN_SLOTS));
        }
        let pos = self.entries.len();
        self.entries.push(Entry { key: Some(key), value });
        self.live += 1;
        self.place(slot(h, pos));
        Ok(None)
    }

    /// Puts an index slot at the first free place from its hash's.
    fn place(&mut self, s: u64) {
        let mask = self.index.len() - 1;
        let mut i = (s >> 32) as usize & mask;
        while self.index[i] != 0 {
            i = (i + 1) & mask;
        }
        self.index[i] = s;
    }

    /// The index rebuilt with `n` slots (a power of two, more than twice the live entries).
    fn resize(&mut self, n: usize) {
        let old = core::mem::replace(&mut self.index, vec![0; n]);
        for s in old.into_iter().filter(|s| *s != 0) {
            self.place(s);
        }
    }

    /// Deletes `key`'s entry, if the table has it: the entry, for the caller to release.
    pub fn delete(&mut self, key: &Handle) -> Option<Entry> {
        let i = self.find(key, hash_of(key))?;
        let pos = entry_of(self.index[i]);
        self.unplace(i);
        let removed = core::mem::replace(&mut self.entries[pos], Entry::HOLE);
        self.live -= 1;
        if pos == self.head {
            while self.entries.get(self.head).is_some_and(|e| e.key.is_none()) {
                self.head += 1;
            }
        }
        let holes = self.entries.len() - self.live;
        if holes >= MIN_HOLES && holes * 2 >= self.entries.len() {
            self.compact();
        }
        Some(removed)
    }

    /// Frees index slot `i`, moving back the slots after it that may move (backward shift), so
    /// that no probe for them meets a free slot before them.
    fn unplace(&mut self, mut i: usize) {
        let mask = self.index.len() - 1;
        let mut j = i;
        loop {
            j = (j + 1) & mask;
            let s = self.index[j];
            if s == 0 {
                break;
            }
            // `s` may fill the free slot when the probe from its home passes `i` before `j`.
            let home = (s >> 32) as usize & mask;
            if (j.wrapping_sub(home) & mask) >= (j.wrapping_sub(i) & mask) {
                self.index[i] = s;
                i = j;
            }
        }
        self.index[i] = 0;
    }

    /// Squeezes the holes out of `entries`, moving the index's slots and the live walks with
    /// their entries (see the module comment); the index shrinks when it is far too large.
    fn compact(&mut self) {
        // `before[p]`: the live entries before position `p`, which is where the entry at `p`
        // lands, and where a walk at `p` goes on.
        let mut before = Vec::with_capacity(self.entries.len() + 1);
        let mut n = 0u32;
        for e in &self.entries {
            before.push(n);
            n += e.key.is_some() as u32;
        }
        before.push(n);
        self.entries.retain(|e| e.key.is_some());
        self.head = 0;
        if self.entries.capacity() > 4 * self.entries.len().max(MIN_SLOTS) {
            self.entries.shrink_to(2 * self.entries.len());
        }
        for s in self.index.iter_mut().filter(|s| **s != 0) {
            *s = slot((*s >> 32) as u32, before[entry_of(*s)] as usize);
        }
        let want = (2 * self.live).next_power_of_two().max(MIN_SLOTS);
        if self.index.len() > 4 * want {
            self.resize(want);
        }
        self.cursors.retain(|w| match w.upgrade() {
            Some(c) => {
                c.set(before[c.get().min(before.len() - 1)] as usize);
                true
            }
            None => false,
        });
    }

    /// Empties the table: its entries, for the caller to release. Every walk in progress goes on
    /// from the start, where the entries added from now on go.
    pub fn clear(&mut self) -> Vec<Entry> {
        self.index = Vec::new();
        self.head = 0;
        self.live = 0;
        self.cursors.retain(|w| match w.upgrade() {
            Some(c) => {
                c.set(0);
                true
            }
            None => false,
        });
        core::mem::take(&mut self.entries)
    }

    /// A new walk from the first entry, which compaction will move with its entries.
    pub fn cursor(&mut self) -> Rc<Cell<usize>> {
        if self.cursors.len() == self.cursors.capacity() {
            self.cursors.retain(|w| w.strong_count() > 0);
        }
        let c = Rc::new(Cell::new(0));
        self.cursors.push(Rc::downgrade(&c));
        c
    }

    /// The next entry of the walk at `cursor` (its key and value), which moves past it; `None`
    /// once the walk is past the last entry.
    #[inline]
    pub fn next(&self, cursor: &Cell<usize>) -> Option<(&Handle, &Handle)> {
        let mut p = cursor.get().max(self.head);
        while let Some(e) = self.entries.get(p) {
            p += 1;
            if let Some(k) = &e.key {
                cursor.set(p);
                return Some((k, &e.value));
            }
        }
        cursor.set(p);
        None
    }

    /// A table with the same entries (new counts on them), no holes, no walks.
    pub fn copy(&self) -> Table {
        let mut t = Table::new();
        for e in &self.entries {
            if let Some(k) = &e.key {
                // The keys are distinct and canonical, so each is appended.
                let _ = t.set(k.clone(), e.value.clone());
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table against a model that never compacts (JS's list with its empty entries): random
    /// sets, deletes and clears of integer keys, with walks started and advanced among them.
    /// Every lookup, the size and every walk's next key agree with the model, through every
    /// compaction and index growth.
    #[test]
    fn agrees_with_an_uncompacted_list() {
        let mut t = Table::new();
        let mut model: Vec<Option<(i32, i32)>> = Vec::new();
        let mut walks: Vec<(Rc<Cell<usize>>, usize)> = Vec::new();
        let mut seed = 12345u64;
        let mut rand = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for step in 0..60_000 {
            let key = rand(600) as i32;
            match rand(100) {
                0..=44 => {
                    t.set(Handle::int(key), Handle::int(step)).ok().unwrap();
                    match model.iter_mut().flatten().find(|(k, _)| *k == key) {
                        Some(e) => e.1 = step,
                        None => model.push(Some((key, step))),
                    }
                }
                45..=89 => {
                    let removed = t.delete(&Handle::int(key)).is_some();
                    let at = model.iter().position(|e| e.is_some_and(|(k, _)| k == key));
                    assert_eq!(removed, at.is_some());
                    if let Some(i) = at {
                        model[i] = None;
                    }
                }
                90 if rand(20) == 0 => {
                    drop(t.clear());
                    model.clear();
                    for w in &mut walks {
                        w.1 = 0;
                    }
                }
                90..=94 if walks.len() < 8 => walks.push((t.cursor(), 0)),
                95..=96 => {
                    // The first key goes, as a queue's or an LRU cache's does.
                    if let Some(i) = model.iter().position(|e| e.is_some()) {
                        let (k, _) = model[i].take().unwrap();
                        assert!(t.delete(&Handle::int(k)).is_some());
                    }
                }
                _ => {
                    // Advance a walk: the table's next key is the model's.
                    if walks.is_empty() {
                        continue;
                    }
                    let w = rand(walks.len() as u64) as usize;
                    let got = t.next(&walks[w].0).map(|(k, _)| k.as_i32().unwrap());
                    let mut p = walks[w].1;
                    let mut want = None;
                    while p < model.len() {
                        p += 1;
                        if let Some((k, _)) = model[p - 1] {
                            want = Some(k);
                            break;
                        }
                    }
                    walks[w].1 = p;
                    assert_eq!(got, want, "step {step}");
                    if got.is_none() || rand(10) == 0 {
                        walks.swap_remove(w);
                    }
                }
            }
            assert_eq!(t.len(), model.iter().flatten().count());
        }
        for k in 0..600 {
            let want = model.iter().flatten().find(|(m, _)| *m == k).map(|(_, v)| *v);
            assert_eq!(t.get(&Handle::int(k)).map(|v| v.as_i32().unwrap()), want);
        }
    }

    /// Keys equal under SameValueZero are one key: NaN, -0 and +0, an integer and its double.
    #[test]
    fn same_value_zero_keys() {
        let mut t = Table::new();
        t.set(Handle::number(f64::NAN), Handle::int(1)).ok().unwrap();
        t.set(Handle::number(-0.0), Handle::int(2)).ok().unwrap();
        t.set(Handle::number(3.0), Handle::int(3)).ok().unwrap();
        assert_eq!(t.len(), 3);
        assert!(t.has(&Handle::number(-f64::NAN)));
        assert!(t.has(&Handle::int(0)));
        assert!(t.has(&Handle::int(3)));
        let c = t.cursor();
        let (k, _) = t.next(&c).unwrap();
        assert!(k.as_f64().unwrap().is_nan());
        let (k, _) = t.next(&c).unwrap();
        assert!(k.as_f64() == Some(0.0) && k.as_f64().unwrap().is_sign_positive());
    }
}
