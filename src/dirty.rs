//! Generation-based invalidation for expensive render resources and layers.

use std::collections::BTreeMap;

/// Monotonic content generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Generation(pub u64);

impl Generation {
    /// Advances with saturation, preserving monotonicity at `u64::MAX`.
    #[must_use]
    pub fn bump(&mut self) -> Self {
        self.0 = self.0.saturating_add(1);
        *self
    }
}

/// Tracks last-seen generations by stable layer/resource key.
#[derive(Clone, Debug, Default)]
pub struct DirtyGenerations<K: Ord> {
    seen: BTreeMap<K, Generation>,
}

impl<K: Ord> DirtyGenerations<K> {
    /// Returns true and updates state when `generation` differs from the last
    /// generation observed for `key`.
    pub fn observe(&mut self, key: K, generation: Generation) -> bool {
        match self.seen.insert(key, generation) {
            Some(previous) => previous != generation,
            None => true,
        }
    }

    /// Removes a key so its next observation is dirty.
    pub fn invalidate(&mut self, key: &K) {
        self.seen.remove(key);
    }

    /// Invalidates every tracked resource.
    pub fn clear(&mut self) {
        self.seen.clear();
    }

    /// Last generation recorded for `key`.
    #[must_use]
    pub fn get(&self, key: &K) -> Option<Generation> {
        self.seen.get(key).copied()
    }
}
