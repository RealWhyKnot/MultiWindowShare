use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessId(pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CreationTime(pub u64);

#[derive(Clone, Copy, Debug)]
pub struct ProcessEntry {
    pub id: ProcessId,
    pub parent_id: ProcessId,
    pub created_at: CreationTime,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AudioPlan {
    pub capture: Vec<ProcessId>,
    pub contains_self: Vec<ProcessId>,
}

#[derive(Debug)]
pub struct ProcessTree {
    entries: HashMap<ProcessId, ProcessEntry>,
}

impl ProcessTree {
    #[must_use]
    pub fn new(entries: &[ProcessEntry]) -> Self {
        Self {
            entries: entries.iter().map(|entry| (entry.id, *entry)).collect(),
        }
    }

    #[must_use]
    pub fn is_ancestor(&self, ancestor: ProcessId, descendant: ProcessId) -> bool {
        let mut current = descendant;
        for _ in 0..self.entries.len() {
            let Some(child) = self.entries.get(&current) else {
                return false;
            };
            if child.parent_id == current {
                return false;
            }
            let Some(parent) = self.entries.get(&child.parent_id) else {
                return false;
            };
            if child.created_at.0 != 0 && parent.created_at > child.created_at {
                return false;
            }
            if parent.id == ancestor {
                return true;
            }
            current = parent.id;
        }
        false
    }

    #[must_use]
    pub fn plan(&self, sources: &[ProcessId], self_id: ProcessId) -> AudioPlan {
        let mut seen = HashSet::with_capacity(sources.len());
        let mut candidates = Vec::with_capacity(sources.len());
        let mut contains_self = Vec::new();
        for &id in sources {
            if !seen.insert(id) {
                continue;
            }
            if id == self_id || self.is_ancestor(id, self_id) {
                contains_self.push(id);
            } else {
                candidates.push(id);
            }
        }
        let capture = candidates
            .iter()
            .copied()
            .filter(|&id| {
                !candidates
                    .iter()
                    .any(|&other| other != id && self.is_ancestor(other, id))
            })
            .collect();
        AudioPlan {
            capture,
            contains_self,
        }
    }
}
