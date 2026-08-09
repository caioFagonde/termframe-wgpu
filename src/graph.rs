//! Small deterministic frame-graph planner for ordering and invalidation.
//!
//! The graph intentionally plans rather than owning application closures. This
//! keeps wgpu resource lifetimes visible to the caller while still centralizing
//! dependency ordering, resource hazards, cycle detection, and dirty propagation.

use crate::{Error, Generation, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Stable render/compute pass identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PassId(pub u64);

/// Stable logical texture/buffer identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceId(pub u64);

/// Resource access mode used to infer hazard edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessMode {
    /// Shader/copy read.
    Read,
    /// Render, storage, or copy write.
    Write,
    /// Read-modify-write access.
    ReadWrite,
}

/// One resource declaration on a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceAccess {
    /// Logical resource.
    pub resource: ResourceId,
    /// Access performed by this pass.
    pub mode: AccessMode,
}

/// Declarative frame-graph pass.
#[derive(Clone, Debug)]
pub struct GraphPass {
    /// Stable identity.
    pub id: PassId,
    /// Debug/UI label.
    pub label: String,
    /// Explicit predecessor passes.
    pub after: Vec<PassId>,
    /// Logical resource access declarations.
    pub resources: Vec<ResourceAccess>,
    /// Content generation; advance only when pass inputs/configuration change.
    pub generation: Generation,
    /// Disabled passes are excluded before validation/planning.
    pub enabled: bool,
}

impl GraphPass {
    /// Creates an enabled pass without dependencies/resources.
    #[must_use]
    pub fn new(id: PassId, label: impl Into<String>, generation: Generation) -> Self {
        Self {
            id,
            label: label.into(),
            after: Vec::new(),
            resources: Vec::new(),
            generation,
            enabled: true,
        }
    }

    /// Adds an explicit predecessor.
    #[must_use]
    pub fn after(mut self, pass: PassId) -> Self {
        self.after.push(pass);
        self
    }

    /// Adds a resource access declaration.
    #[must_use]
    pub fn access(mut self, resource: ResourceId, mode: AccessMode) -> Self {
        self.resources.push(ResourceAccess { resource, mode });
        self
    }
}

/// One pass in executable topological order.
#[derive(Clone, Debug)]
pub struct PlannedPass {
    /// Pass identity.
    pub id: PassId,
    /// Pass label.
    pub label: String,
    /// Own generation changed or an upstream dependency was dirty.
    pub dirty: bool,
}

/// Validated topological schedule.
#[derive(Clone, Debug, Default)]
pub struct RenderPlan {
    /// Ordered enabled passes.
    pub passes: Vec<PlannedPass>,
}

impl RenderPlan {
    /// Whether any pass needs re-encoding/recomputation.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.passes.iter().any(|pass| pass.dirty)
    }

    /// Dirty pass ids in execution order.
    pub fn dirty_passes(&self) -> impl Iterator<Item = PassId> + '_ {
        self.passes
            .iter()
            .filter(|pass| pass.dirty)
            .map(|pass| pass.id)
    }
}

/// Stateful planner retaining generations from the previously accepted frame.
#[derive(Clone, Debug, Default)]
pub struct FrameGraph {
    seen: BTreeMap<PassId, Generation>,
}

impl FrameGraph {
    /// Compiles explicit and inferred hazard edges, detects cycles, and records
    /// current generations as the new baseline.
    pub fn plan(&mut self, passes: &[GraphPass]) -> Result<RenderPlan> {
        let enabled = passes
            .iter()
            .filter(|pass| pass.enabled)
            .collect::<Vec<_>>();
        let by_id = enabled
            .iter()
            .map(|pass| (pass.id, *pass))
            .collect::<BTreeMap<_, _>>();
        if by_id.len() != enabled.len() {
            return Err(Error::Graph("duplicate enabled pass id".to_owned()));
        }

        let mut predecessors = enabled
            .iter()
            .map(|pass| (pass.id, BTreeSet::new()))
            .collect::<BTreeMap<_, _>>();
        for pass in &enabled {
            for dependency in &pass.after {
                if !by_id.contains_key(dependency) {
                    return Err(Error::Graph(format!(
                        "pass `{}` depends on missing/disabled pass {:?}",
                        pass.label, dependency
                    )));
                }
                predecessors.get_mut(&pass.id).unwrap().insert(*dependency);
            }
        }

        // Infer data hazards in declaration order. This supplies deterministic
        // write→read, write→write, and read→write ordering without hidden wgpu
        // aliasing or synchronization assumptions.
        let mut last_writer = BTreeMap::<ResourceId, PassId>::new();
        let mut readers = BTreeMap::<ResourceId, BTreeSet<PassId>>::new();
        for pass in &enabled {
            for access in &pass.resources {
                match access.mode {
                    AccessMode::Read => {
                        if let Some(writer) = last_writer.get(&access.resource) {
                            predecessors.get_mut(&pass.id).unwrap().insert(*writer);
                        }
                        readers.entry(access.resource).or_default().insert(pass.id);
                    }
                    AccessMode::Write | AccessMode::ReadWrite => {
                        if let Some(writer) = last_writer.get(&access.resource) {
                            predecessors.get_mut(&pass.id).unwrap().insert(*writer);
                        }
                        if let Some(active_readers) = readers.remove(&access.resource) {
                            predecessors
                                .get_mut(&pass.id)
                                .unwrap()
                                .extend(active_readers);
                        }
                        last_writer.insert(access.resource, pass.id);
                    }
                }
            }
        }

        let order = topological_order(&predecessors)?;
        let mut dirty = BTreeSet::new();
        let mut planned = Vec::with_capacity(order.len());
        for id in order {
            let pass = by_id[&id];
            let own_dirty = self.seen.get(&id).copied() != Some(pass.generation);
            let upstream_dirty = predecessors[&id]
                .iter()
                .any(|predecessor| dirty.contains(predecessor));
            let is_dirty = own_dirty || upstream_dirty;
            if is_dirty {
                dirty.insert(id);
            }
            planned.push(PlannedPass {
                id,
                label: pass.label.clone(),
                dirty: is_dirty,
            });
            self.seen.insert(id, pass.generation);
        }
        self.seen.retain(|id, _| by_id.contains_key(id));
        Ok(RenderPlan { passes: planned })
    }

    /// Makes every enabled pass dirty on the next plan.
    pub fn invalidate_all(&mut self) {
        self.seen.clear();
    }
}

fn topological_order(predecessors: &BTreeMap<PassId, BTreeSet<PassId>>) -> Result<Vec<PassId>> {
    let mut indegree = predecessors
        .iter()
        .map(|(&id, dependencies)| (id, dependencies.len()))
        .collect::<BTreeMap<_, _>>();
    let mut successors = BTreeMap::<PassId, Vec<PassId>>::new();
    for (&id, dependencies) in predecessors {
        for dependency in dependencies {
            successors.entry(*dependency).or_default().push(id);
        }
    }
    let mut ready = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(&id, _)| id)
        .collect::<VecDeque<_>>();
    let mut order = Vec::with_capacity(indegree.len());
    while let Some(id) = ready.pop_front() {
        order.push(id);
        if let Some(next) = successors.get(&id) {
            for successor in next {
                let degree = indegree.get_mut(successor).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    ready.push_back(*successor);
                }
            }
        }
    }
    if order.len() != predecessors.len() {
        return Err(Error::Graph(
            "dependency/resource cycle detected".to_owned(),
        ));
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hazards_order_and_propagate_dirty_state() {
        let texture = ResourceId(1);
        let passes = [
            GraphPass::new(PassId(1), "compute", Generation(1)).access(texture, AccessMode::Write),
            GraphPass::new(PassId(2), "shade", Generation(1)).access(texture, AccessMode::Read),
        ];
        let mut graph = FrameGraph::default();
        let first = graph.plan(&passes).unwrap();
        assert_eq!(
            first.dirty_passes().collect::<Vec<_>>(),
            [PassId(1), PassId(2)]
        );
        assert!(!graph.plan(&passes).unwrap().is_dirty());

        let changed = [
            GraphPass::new(PassId(1), "compute", Generation(2)).access(texture, AccessMode::Write),
            passes[1].clone(),
        ];
        assert_eq!(
            graph
                .plan(&changed)
                .unwrap()
                .dirty_passes()
                .collect::<Vec<_>>(),
            [PassId(1), PassId(2)]
        );
    }

    #[test]
    fn cycles_are_rejected() {
        let passes = [
            GraphPass::new(PassId(1), "a", Generation(1)).after(PassId(2)),
            GraphPass::new(PassId(2), "b", Generation(1)).after(PassId(1)),
        ];
        assert!(FrameGraph::default().plan(&passes).is_err());
    }
}
