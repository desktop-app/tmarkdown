//! map.c, references.c and footnotes.c: label maps with cmark's lookup
//! order and its reference expansion limit.

use crate::node::{NodeId, Str};
use crate::strbuf;
use crate::utf8;

pub const MAX_LINK_LABEL_LENGTH: usize = 1000;

/// normalize_map_label: case folded, trimmed, inner whitespace collapsed;
/// None for an empty label.
pub fn normalize_label(label: &[u8]) -> Option<Vec<u8>> {
    if label.is_empty() {
        return None;
    }
    let mut normalized = Vec::with_capacity(label.len());
    utf8::case_fold(&mut normalized, label);
    strbuf::trim(&mut normalized);
    strbuf::normalize_whitespace(&mut normalized);
    // The C compares NUL-terminated strings.
    if let Some(nul) = normalized.iter().position(|&c| c == 0) {
        normalized.truncate(nul);
    }
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

struct Entry<T> {
    label: Vec<u8>,
    size: usize,
    value: T,
}

/// cmark_map: entries in creation order, sorted and deduplicated on the
/// first lookup so that the earliest entry of a label wins.
pub struct Map<T> {
    entries: Vec<Entry<T>>,
    sorted: Option<Vec<u32>>,
    pub ref_size: usize,
    pub max_ref_size: usize,
}

impl<T: Copy> Default for Map<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy> Map<T> {
    pub fn new() -> Map<T> {
        Map {
            entries: Vec::new(),
            sorted: None,
            ref_size: 0,
            max_ref_size: u32::MAX as usize,
        }
    }

    /// Adds an entry under an already normalized label.
    pub fn insert(&mut self, label: Vec<u8>, size: usize, value: T) {
        debug_assert!(self.sorted.is_none());
        self.entries.push(Entry { label, size, value });
    }

    pub fn is_sorted(&self) -> bool {
        self.sorted.is_some()
    }

    fn sort(&mut self) {
        let mut order: Vec<u32> = (0..self.entries.len() as u32).collect();
        let entries = &self.entries;
        // By label, then by age: the earliest entry of a label comes first.
        order.sort_by(|&a, &b| {
            entries[a as usize]
                .label
                .cmp(&entries[b as usize].label)
                .then(a.cmp(&b))
        });
        order.dedup_by(|b, a| entries[*a as usize].label == entries[*b as usize].label);
        self.sorted = Some(order);
    }

    /// The map's size as the C keeps it: deduplicated once sorted.
    fn size(&self) -> usize {
        match &self.sorted {
            Some(sorted) => sorted.len(),
            None => self.entries.len(),
        }
    }

    /// cmark_map_lookup: the entry's index and value.
    pub fn lookup(&mut self, label: &[u8]) -> Option<(usize, T)> {
        if label.is_empty() || label.len() > MAX_LINK_LABEL_LENGTH {
            return None;
        }
        if self.size() == 0 {
            return None;
        }
        let norm = normalize_label(label)?;
        if self.sorted.is_none() {
            self.sort();
        }
        let sorted = self.sorted.as_ref().unwrap();
        let entries = &self.entries;
        let found = sorted
            .binary_search_by(|&i| entries[i as usize].label.as_slice().cmp(&norm))
            .ok()?;
        let index = sorted[found] as usize;
        let entry = &self.entries[index];
        if entry.size > self.max_ref_size - self.ref_size {
            return None;
        }
        self.ref_size += entry.size;
        Some((index, entry.value))
    }

    /// The sorted, deduplicated entries' indices (map->sorted).
    pub fn sorted(&self) -> Option<&[u32]> {
        self.sorted.as_deref()
    }

    pub fn value(&self, index: usize) -> T {
        self.entries[index].value
    }

    pub fn set_value(&mut self, index: usize, value: T) {
        self.entries[index].value = value;
    }

    /// All entries, in creation order.
    pub fn values(&self) -> impl Iterator<Item = T> + '_ {
        self.entries.iter().map(|e| e.value)
    }
}

/// A link reference definition: cleaned url and title.
#[derive(Clone, Copy)]
pub struct Reference {
    pub url: Str,
    pub title: Str,
}

/// A footnote definition and the index of its first reference.
#[derive(Clone, Copy)]
pub struct Footnote {
    pub node: NodeId,
    pub ix: u32,
}

pub type RefMap = Map<Reference>;
pub type FootnoteMap = Map<Footnote>;
