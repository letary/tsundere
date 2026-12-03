//! A set of characters as sorted ranges: what a class, an escape like `\w` or a property
//! escape stands for while a pattern is compiled. A character is a code point (with `u` / `v`)
//! or a code unit (without), so the largest one depends on the flags (`MAX_UNIT`, `MAX_CODE_POINT`).
//!
//! The ranges are inclusive, sorted, disjoint and never adjacent, so two equal sets have equal
//! range lists.

/// The largest character without `u` / `v`: a code unit.
pub(crate) const MAX_UNIT: u32 = 0xffff;
/// The largest character with `u` / `v`: a code point.
pub(crate) const MAX_CODE_POINT: u32 = 0x10_ffff;

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(crate) struct CharSet {
    ranges: Vec<(u32, u32)>,
}

impl CharSet {
    pub(crate) fn new() -> CharSet {
        CharSet { ranges: Vec::new() }
    }

    /// The set of one character.
    pub(crate) fn single(c: u32) -> CharSet {
        CharSet { ranges: vec![(c, c)] }
    }

    /// The set of the characters `a..=b`.
    pub(crate) fn range(a: u32, b: u32) -> CharSet {
        CharSet { ranges: vec![(a, b)] }
    }

    /// A set from ranges in any order, overlapping or not.
    pub(crate) fn from_ranges(mut r: Vec<(u32, u32)>) -> CharSet {
        r.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::with_capacity(r.len());
        for (a, b) in r {
            match out.last_mut() {
                Some(last) if a <= last.1.saturating_add(1) => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        CharSet { ranges: out }
    }

    pub(crate) fn ranges(&self) -> &[(u32, u32)] {
        &self.ranges
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// How many characters the set has.
    pub(crate) fn count(&self) -> u64 {
        self.ranges.iter().map(|&(a, b)| (b - a) as u64 + 1).sum()
    }

    pub(crate) fn contains(&self, c: u32) -> bool {
        let i = self.ranges.partition_point(|r| r.1 < c);
        i < self.ranges.len() && self.ranges[i].0 <= c
    }

    /// Adds the characters `a..=b`. Ranges added in order are appended without a search.
    pub(crate) fn add(&mut self, a: u32, b: u32) {
        match self.ranges.last_mut() {
            None => self.ranges.push((a, b)),
            Some(last) if a > last.1.saturating_add(1) => self.ranges.push((a, b)),
            Some(last) if a >= last.0 => last.1 = last.1.max(b),
            _ => {
                // Somewhere before the last range: merge with every range it touches.
                let from = self.ranges.partition_point(|r| r.1.saturating_add(1) < a);
                let to = self.ranges.partition_point(|r| r.0 <= b.saturating_add(1));
                if from == to {
                    self.ranges.insert(from, (a, b));
                } else {
                    let lo = a.min(self.ranges[from].0);
                    let hi = b.max(self.ranges[to - 1].1);
                    self.ranges.splice(from..to, [(lo, hi)]);
                }
            }
        }
    }

    pub(crate) fn add_set(&mut self, other: &CharSet) {
        if other.ranges.is_empty() {
            return;
        }
        if self.ranges.is_empty() {
            self.ranges = other.ranges.clone();
            return;
        }
        let mut all = Vec::with_capacity(self.ranges.len() + other.ranges.len());
        all.extend_from_slice(&self.ranges);
        all.extend_from_slice(&other.ranges);
        *self = CharSet::from_ranges(all);
    }

    /// The characters `0..=max` that are not in the set.
    pub(crate) fn complement(&self, max: u32) -> CharSet {
        let mut out = Vec::with_capacity(self.ranges.len() + 1);
        let mut next = 0u32;
        for &(a, b) in &self.ranges {
            if a > max {
                break;
            }
            if a > next {
                out.push((next, a - 1));
            }
            next = b.saturating_add(1);
        }
        if next <= max {
            out.push((next, max));
        }
        CharSet { ranges: out }
    }

    pub(crate) fn intersect(&self, other: &CharSet) -> CharSet {
        let (mut i, mut j) = (0, 0);
        let mut out = Vec::new();
        while i < self.ranges.len() && j < other.ranges.len() {
            let (a, b) = self.ranges[i];
            let (c, d) = other.ranges[j];
            let lo = a.max(c);
            let hi = b.min(d);
            if lo <= hi {
                out.push((lo, hi));
            }
            if b < d {
                i += 1;
            } else {
                j += 1;
            }
        }
        CharSet { ranges: out }
    }

    pub(crate) fn subtract(&self, other: &CharSet) -> CharSet {
        // In u64, so that the end of a range plus one never overflows.
        let mut out = Vec::new();
        let mut j = 0;
        for &(a0, b) in &self.ranges {
            let (mut a, b) = (a0 as u64, b as u64);
            while j < other.ranges.len() && (other.ranges[j].1 as u64) < a {
                j += 1;
            }
            let mut k = j;
            while a <= b && k < other.ranges.len() && (other.ranges[k].0 as u64) <= b {
                let (c, d) = (other.ranges[k].0 as u64, other.ranges[k].1 as u64);
                if c > a {
                    out.push((a as u32, (c - 1) as u32));
                }
                a = a.max(d + 1);
                k += 1;
            }
            if a <= b {
                out.push((a as u32, b as u32));
            }
        }
        CharSet { ranges: out }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(r: &[(u32, u32)]) -> CharSet {
        CharSet::from_ranges(r.to_vec())
    }

    #[test]
    fn add_merges() {
        let mut s = CharSet::new();
        s.add(10, 20);
        s.add(30, 40);
        s.add(0, 2);
        s.add(21, 29);
        assert_eq!(s.ranges(), &[(0, 2), (10, 40)]);
        s.add(3, 9);
        assert_eq!(s.ranges(), &[(0, 40)]);
        s.add(50, 50);
        s.add(45, 46);
        assert_eq!(s.ranges(), &[(0, 40), (45, 46), (50, 50)]);
    }

    #[test]
    fn operations() {
        let a = set(&[(0, 10), (20, 30)]);
        let b = set(&[(5, 25)]);
        assert_eq!(a.intersect(&b).ranges(), &[(5, 10), (20, 25)]);
        assert_eq!(a.subtract(&b).ranges(), &[(0, 4), (26, 30)]);
        assert_eq!(b.subtract(&a).ranges(), &[(11, 19)]);
        assert_eq!(a.complement(40).ranges(), &[(11, 19), (31, 40)]);
        assert_eq!(CharSet::new().complement(5).ranges(), &[(0, 5)]);
        assert!(a.contains(0) && a.contains(25) && !a.contains(15) && !a.contains(31));
        assert_eq!(set(&[(0, u32::MAX)]).subtract(&set(&[(5, u32::MAX)])).ranges(), &[(0, 4)]);
    }
}
