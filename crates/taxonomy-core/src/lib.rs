//! Reusable, evidence-aware taxonomy graph operations.
//!
//! Paths are analytical graph paths only. They do not imply semantic
//! equivalence, especially when they contain approximate or observed edges.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Classification {
    pub id: String,
    pub system_id: String,
    pub release_id: String,
    pub external_code: String,
    pub label: String,
    pub active: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationshipType {
    BelongsTo,
    BroaderThan,
    NarrowerThan,
    ExactMatch,
    CloseMatch,
    RelatedMatch,
    ObservedMapping,
    PossibleMapping,
    Supersedes,
    ReplacedBy,
}

impl RelationshipType {
    fn is_hierarchy(self) -> bool {
        matches!(
            self,
            Self::BelongsTo | Self::BroaderThan | Self::NarrowerThan
        )
    }

    fn is_mapping(self) -> bool {
        matches!(
            self,
            Self::ExactMatch
                | Self::CloseMatch
                | Self::RelatedMatch
                | Self::ObservedMapping
                | Self::PossibleMapping
        )
    }

    fn child_parent<'a>(self, source: &'a str, target: &'a str) -> Option<(&'a str, &'a str)> {
        match self {
            Self::BelongsTo | Self::NarrowerThan => Some((source, target)),
            Self::BroaderThan => Some((target, source)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStrength {
    Verified,
    Strong,
    Moderate,
    Weak,
    Unknown,
    Conflicting,
}

impl EvidenceStrength {
    fn at_least(self, minimum: Self) -> bool {
        let rank = |value| match value {
            Self::Weak => Some(1),
            Self::Moderate => Some(2),
            Self::Strong => Some(3),
            Self::Verified => Some(4),
            Self::Unknown | Self::Conflicting => None,
        };
        rank(self)
            .zip(rank(minimum))
            .is_some_and(|(actual, required)| actual >= required)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Candidate,
    UnderReview,
    Accepted,
    Rejected,
    Disputed,
    Superseded,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub source_url: String,
    pub description: String,
    pub strength: EvidenceStrength,
    pub supports: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Relationship {
    pub source_id: String,
    pub target_id: String,
    pub relationship_type: RelationshipType,
    pub review_status: ReviewStatus,
    pub evidence: Vec<Evidence>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GraphError {
    DuplicateClassification(String),
    MissingClassification(String),
    SelfRelationship(String),
    CrossReleaseHierarchy,
    HierarchyCrossesSystems,
    MappingWithinOneSystem,
    AcceptedMappingNeedsEvidence,
    ExactMatchNeedsVerifiedEvidence,
    HierarchyCycle { child: String, parent: String },
    DuplicateRelationship,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TaxonomyGraph {
    classifications: BTreeMap<String, Classification>,
    relationships: Vec<Relationship>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct GraphStatistics {
    pub classifications: usize,
    pub relationships: usize,
    pub hierarchy_relationships: usize,
    pub mapping_relationships: usize,
    pub accepted_mappings: usize,
    pub connected_components: usize,
    pub hierarchy_cycles: usize,
    pub orphan_classifications: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MappingCoverage {
    pub eligible: usize,
    pub mapped: usize,
    pub coverage: Option<f64>,
}

impl TaxonomyGraph {
    pub fn add_classification(&mut self, classification: Classification) -> Result<(), GraphError> {
        if self.classifications.contains_key(&classification.id) {
            return Err(GraphError::DuplicateClassification(classification.id));
        }
        self.classifications
            .insert(classification.id.clone(), classification);
        Ok(())
    }

    pub fn add_relationship(&mut self, relationship: Relationship) -> Result<(), GraphError> {
        let source = self
            .classifications
            .get(&relationship.source_id)
            .ok_or_else(|| GraphError::MissingClassification(relationship.source_id.clone()))?;
        let target = self
            .classifications
            .get(&relationship.target_id)
            .ok_or_else(|| GraphError::MissingClassification(relationship.target_id.clone()))?;
        if relationship.source_id == relationship.target_id {
            return Err(GraphError::SelfRelationship(relationship.source_id));
        }
        if relationship.relationship_type.is_hierarchy() {
            if source.system_id != target.system_id {
                return Err(GraphError::HierarchyCrossesSystems);
            }
            if source.release_id != target.release_id {
                return Err(GraphError::CrossReleaseHierarchy);
            }
            if let Some((child, parent)) = relationship
                .relationship_type
                .child_parent(&relationship.source_id, &relationship.target_id)
                && self.is_ancestor(child, parent)
            {
                return Err(GraphError::HierarchyCycle {
                    child: child.to_owned(),
                    parent: parent.to_owned(),
                });
            }
        }
        if relationship.relationship_type.is_mapping() {
            if source.system_id == target.system_id {
                return Err(GraphError::MappingWithinOneSystem);
            }
            if relationship.review_status == ReviewStatus::Accepted
                && relationship.evidence.is_empty()
            {
                return Err(GraphError::AcceptedMappingNeedsEvidence);
            }
            if relationship.relationship_type == RelationshipType::ExactMatch
                && !relationship.evidence.iter().any(|evidence| {
                    evidence.supports && evidence.strength == EvidenceStrength::Verified
                })
            {
                return Err(GraphError::ExactMatchNeedsVerifiedEvidence);
            }
        }
        if self.relationships.iter().any(|existing| {
            existing.source_id == relationship.source_id
                && existing.target_id == relationship.target_id
                && existing.relationship_type == relationship.relationship_type
        }) {
            return Err(GraphError::DuplicateRelationship);
        }
        self.relationships.push(relationship);
        self.relationships.sort_by(|a, b| {
            (&a.source_id, &a.target_id, a.relationship_type).cmp(&(
                &b.source_id,
                &b.target_id,
                b.relationship_type,
            ))
        });
        Ok(())
    }

    pub fn classification(&self, id: &str) -> Option<&Classification> {
        self.classifications.get(id)
    }

    pub fn classifications(&self) -> impl Iterator<Item = &Classification> {
        self.classifications.values()
    }

    pub fn relationships(&self) -> &[Relationship] {
        &self.relationships
    }

    pub fn ancestors(&self, id: &str, max_depth: usize) -> Vec<String> {
        self.traverse_hierarchy(id, max_depth, true)
    }

    pub fn descendants(&self, id: &str, max_depth: usize) -> Vec<String> {
        self.traverse_hierarchy(id, max_depth, false)
    }

    fn traverse_hierarchy(&self, id: &str, max_depth: usize, upward: bool) -> Vec<String> {
        if !self.classifications.contains_key(id) || max_depth == 0 {
            return Vec::new();
        }
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::from([(id.to_owned(), 0usize)]);
        while let Some((current, depth)) = queue.pop_front() {
            if depth == max_depth {
                continue;
            }
            for edge in &self.relationships {
                let parent_edge = edge
                    .relationship_type
                    .child_parent(&edge.source_id, &edge.target_id);
                let next = parent_edge.and_then(|(child, parent)| {
                    if upward && child == current {
                        Some(parent)
                    } else if !upward && parent == current {
                        Some(child)
                    } else {
                        None
                    }
                });
                if let Some(next) = next
                    && seen.insert(next.to_owned())
                {
                    queue.push_back((next.to_owned(), depth + 1));
                }
            }
        }
        seen.into_iter().collect()
    }

    pub fn neighbors(
        &self,
        id: &str,
        relationship_types: &BTreeSet<RelationshipType>,
        minimum_evidence: Option<EvidenceStrength>,
        review_status: Option<ReviewStatus>,
    ) -> Vec<String> {
        let mut result = BTreeSet::new();
        for edge in &self.relationships {
            if !relationship_types.is_empty()
                && !relationship_types.contains(&edge.relationship_type)
            {
                continue;
            }
            if review_status.is_some_and(|status| edge.review_status != status) {
                continue;
            }
            if minimum_evidence.is_some_and(|minimum| {
                !edge
                    .evidence
                    .iter()
                    .any(|evidence| evidence.supports && evidence.strength.at_least(minimum))
            }) {
                continue;
            }
            if edge.source_id == id {
                result.insert(edge.target_id.clone());
            }
            if edge.target_id == id {
                result.insert(edge.source_id.clone());
            }
        }
        result.into_iter().collect()
    }

    /// Breadth-first graph path for analysis; it is not a semantic inference.
    pub fn shortest_path(&self, source: &str, target: &str) -> Option<Vec<String>> {
        if !self.classifications.contains_key(source) || !self.classifications.contains_key(target)
        {
            return None;
        }
        let mut predecessor = BTreeMap::from([(source.to_owned(), None::<String>)]);
        let mut queue = VecDeque::from([source.to_owned()]);
        while let Some(current) = queue.pop_front() {
            if current == target {
                break;
            }
            for edge in &self.relationships {
                let next = if edge.source_id == current {
                    Some(&edge.target_id)
                } else if edge.target_id == current {
                    Some(&edge.source_id)
                } else {
                    None
                };
                if let Some(next) = next
                    && !predecessor.contains_key(next)
                {
                    predecessor.insert(next.clone(), Some(current.clone()));
                    queue.push_back(next.clone());
                }
            }
        }
        if !predecessor.contains_key(target) {
            return None;
        }
        let mut path = Vec::new();
        let mut current = target.to_owned();
        loop {
            path.push(current.clone());
            match predecessor.get(&current)? {
                Some(previous) => current = previous.clone(),
                None => break,
            }
        }
        path.reverse();
        Some(path)
    }

    pub fn mapping_coverage(&self, source_system: &str, target_system: &str) -> MappingCoverage {
        let eligible: BTreeSet<&str> = self
            .classifications
            .values()
            .filter(|classification| {
                classification.system_id == source_system && classification.active != Some(false)
            })
            .map(|classification| classification.id.as_str())
            .collect();
        let mapped: BTreeSet<&str> = self
            .relationships
            .iter()
            .filter(|edge| {
                edge.relationship_type.is_mapping() && edge.review_status == ReviewStatus::Accepted
            })
            .filter_map(|edge| {
                let source = self.classifications.get(&edge.source_id)?;
                let target = self.classifications.get(&edge.target_id)?;
                if source.system_id == source_system && target.system_id == target_system {
                    Some(source.id.as_str())
                } else if target.system_id == source_system && source.system_id == target_system {
                    Some(target.id.as_str())
                } else {
                    None
                }
            })
            .collect();
        let mapped = eligible.intersection(&mapped).count();
        MappingCoverage {
            eligible: eligible.len(),
            mapped,
            coverage: (!eligible.is_empty()).then_some(mapped as f64 / eligible.len() as f64),
        }
    }

    pub fn hierarchy_cycles(&self) -> Vec<Vec<String>> {
        let mut cycles = Vec::new();
        let mut state: BTreeMap<String, u8> = BTreeMap::new();
        let mut stack: Vec<String> = Vec::new();
        for id in self.classifications.keys() {
            self.visit_hierarchy(id, &mut state, &mut stack, &mut cycles);
        }
        cycles.sort();
        cycles.dedup();
        cycles
    }

    fn visit_hierarchy(
        &self,
        current: &str,
        state: &mut BTreeMap<String, u8>,
        stack: &mut Vec<String>,
        cycles: &mut Vec<Vec<String>>,
    ) {
        match state.get(current).copied().unwrap_or(0) {
            2 => return,
            1 => {
                if let Some(start) = stack.iter().position(|item| item == current) {
                    cycles.push(stack[start..].to_vec());
                }
                return;
            }
            _ => {}
        }
        state.insert(current.to_owned(), 1);
        stack.push(current.to_owned());
        for (child, parent) in self.parent_edges() {
            if child == current {
                self.visit_hierarchy(parent, state, stack, cycles);
            }
        }
        stack.pop();
        state.insert(current.to_owned(), 2);
    }

    pub fn connected_components(&self) -> Vec<Vec<String>> {
        let mut visited = BTreeSet::new();
        let mut components = Vec::new();
        for start in self.classifications.keys() {
            if visited.contains(start) {
                continue;
            }
            let mut component = BTreeSet::new();
            let mut queue = VecDeque::from([start.clone()]);
            visited.insert(start.clone());
            while let Some(current) = queue.pop_front() {
                component.insert(current.clone());
                for edge in &self.relationships {
                    let next = if edge.source_id == current {
                        Some(&edge.target_id)
                    } else if edge.target_id == current {
                        Some(&edge.source_id)
                    } else {
                        None
                    };
                    if let Some(next) = next
                        && visited.insert(next.clone())
                    {
                        queue.push_back(next.clone());
                    }
                }
            }
            components.push(component.into_iter().collect());
        }
        components
    }

    pub fn degree(&self, id: &str) -> usize {
        self.relationships
            .iter()
            .filter(|edge| edge.source_id == id || edge.target_id == id)
            .count()
    }

    pub fn statistics(&self) -> GraphStatistics {
        let hierarchy_nodes: BTreeSet<&str> = self
            .parent_edges()
            .into_iter()
            .flat_map(|(child, parent)| [child, parent])
            .collect();
        GraphStatistics {
            classifications: self.classifications.len(),
            relationships: self.relationships.len(),
            hierarchy_relationships: self
                .relationships
                .iter()
                .filter(|r| r.relationship_type.is_hierarchy())
                .count(),
            mapping_relationships: self
                .relationships
                .iter()
                .filter(|r| r.relationship_type.is_mapping())
                .count(),
            accepted_mappings: self
                .relationships
                .iter()
                .filter(|r| {
                    r.relationship_type.is_mapping() && r.review_status == ReviewStatus::Accepted
                })
                .count(),
            connected_components: self.connected_components().len(),
            hierarchy_cycles: self.hierarchy_cycles().len(),
            orphan_classifications: self
                .classifications
                .keys()
                .filter(|id| !hierarchy_nodes.contains(id.as_str()))
                .count(),
        }
    }

    fn parent_edges(&self) -> Vec<(&str, &str)> {
        self.relationships
            .iter()
            .filter_map(|edge| {
                edge.relationship_type
                    .child_parent(&edge.source_id, &edge.target_id)
            })
            .collect()
    }

    fn is_ancestor(&self, candidate_child: &str, candidate_parent: &str) -> bool {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::from([candidate_parent.to_owned()]);
        while let Some(current) = queue.pop_front() {
            if current == candidate_child {
                return true;
            }
            if !visited.insert(current.clone()) {
                continue;
            }
            for (child, parent) in self.parent_edges() {
                if child == current {
                    queue.push_back(parent.to_owned());
                }
            }
        }
        false
    }
}

pub fn shannon_entropy(counts: &BTreeMap<String, u64>) -> Option<f64> {
    let total: u64 = counts.values().sum();
    if total == 0 {
        return None;
    }
    let entropy: f64 = counts
        .values()
        .filter(|&&count| count > 0)
        .map(|&count| {
            let probability = count as f64 / total as f64;
            -probability * probability.log2()
        })
        .sum();
    Some(if entropy.abs() < f64::EPSILON {
        0.0
    } else {
        entropy
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classification(id: &str, system: &str, code: &str) -> Classification {
        Classification {
            id: id.into(),
            system_id: system.into(),
            release_id: format!("{system}-2025"),
            external_code: code.into(),
            label: code.into(),
            active: Some(true),
        }
    }

    fn evidence(strength: EvidenceStrength, supports: bool) -> Evidence {
        Evidence {
            source_url: "https://example.test/source".into(),
            description: "Test evidence".into(),
            strength,
            supports,
        }
    }

    fn edge(source: &str, target: &str, kind: RelationshipType) -> Relationship {
        Relationship {
            source_id: source.into(),
            target_id: target.into(),
            relationship_type: kind,
            review_status: ReviewStatus::Candidate,
            evidence: Vec::new(),
        }
    }

    fn sample_graph() -> TaxonomyGraph {
        let mut graph = TaxonomyGraph::default();
        graph
            .add_classification(classification("city:0110", "city", "0110"))
            .unwrap();
        graph
            .add_classification(classification("city:01", "city", "01"))
            .unwrap();
        graph
            .add_classification(classification("nibrs:09A", "nibrs", "09A"))
            .unwrap();
        graph
            .add_relationship(edge("city:0110", "city:01", RelationshipType::BelongsTo))
            .unwrap();
        graph
    }

    #[test]
    fn namespace_codes_are_not_global_identities() {
        let mut graph = TaxonomyGraph::default();
        graph
            .add_classification(classification("city:01", "city", "01"))
            .unwrap();
        graph
            .add_classification(classification("fbi:01", "fbi", "01"))
            .unwrap();
        assert_eq!(graph.classifications().count(), 2);
    }

    #[test]
    fn hierarchy_traversal_and_depth_are_deterministic() {
        let graph = sample_graph();
        assert_eq!(graph.ancestors("city:0110", 2), vec!["city:01"]);
        assert_eq!(graph.descendants("city:01", 1), vec!["city:0110"]);
        assert_eq!(graph.ancestors("city:0110", 0), Vec::<String>::new());
    }

    #[test]
    fn hierarchy_cycles_are_rejected_and_only_hierarchy_edges_count() {
        let mut graph = sample_graph();
        let result =
            graph.add_relationship(edge("city:01", "city:0110", RelationshipType::BelongsTo));
        assert!(matches!(result, Err(GraphError::HierarchyCycle { .. })));
        assert!(graph.hierarchy_cycles().is_empty());
    }

    #[test]
    fn many_to_many_mappings_require_evidence_when_accepted() {
        let mut graph = sample_graph();
        let mut mapping = edge("city:0110", "nibrs:09A", RelationshipType::RelatedMatch);
        mapping.review_status = ReviewStatus::Accepted;
        assert_eq!(
            graph.add_relationship(mapping.clone()),
            Err(GraphError::AcceptedMappingNeedsEvidence)
        );
        mapping
            .evidence
            .push(evidence(EvidenceStrength::Moderate, true));
        graph.add_relationship(mapping).unwrap();
        let mut another = edge("city:01", "nibrs:09A", RelationshipType::RelatedMatch);
        another.review_status = ReviewStatus::Accepted;
        another
            .evidence
            .push(evidence(EvidenceStrength::Weak, true));
        graph.add_relationship(another).unwrap();
        assert_eq!(graph.mapping_coverage("city", "nibrs").mapped, 2);
    }

    #[test]
    fn exact_match_needs_verified_supporting_evidence() {
        let mut graph = sample_graph();
        let mut mapping = edge("city:0110", "nibrs:09A", RelationshipType::ExactMatch);
        mapping
            .evidence
            .push(evidence(EvidenceStrength::Strong, true));
        assert_eq!(
            graph.add_relationship(mapping.clone()),
            Err(GraphError::ExactMatchNeedsVerifiedEvidence)
        );
        mapping
            .evidence
            .push(evidence(EvidenceStrength::Verified, true));
        graph.add_relationship(mapping).unwrap();
    }

    #[test]
    fn path_and_neighborhood_keep_analytical_relations_visible() {
        let mut graph = sample_graph();
        let mut mapping = edge("city:0110", "nibrs:09A", RelationshipType::ObservedMapping);
        mapping
            .evidence
            .push(evidence(EvidenceStrength::Strong, true));
        graph.add_relationship(mapping).unwrap();
        assert_eq!(
            graph.shortest_path("city:0110", "nibrs:09A").unwrap(),
            vec!["city:0110", "nibrs:09A"]
        );
        let neighbors = graph.neighbors(
            "city:0110",
            &BTreeSet::new(),
            Some(EvidenceStrength::Moderate),
            None,
        );
        assert_eq!(neighbors, vec!["nibrs:09A"]);
    }

    #[test]
    fn entropy_handles_empty_and_balanced_distributions() {
        assert_eq!(shannon_entropy(&BTreeMap::new()), None);
        let counts = BTreeMap::from([("a".to_owned(), 2), ("b".to_owned(), 2)]);
        assert_eq!(shannon_entropy(&counts), Some(1.0));
        assert_eq!(
            shannon_entropy(&BTreeMap::from([("a".to_owned(), 4)])),
            Some(0.0)
        );
    }

    #[test]
    fn shortest_path_returns_none_for_disconnected_nodes() {
        let graph = sample_graph();
        assert_eq!(graph.shortest_path("city:0110", "nibrs:09A"), None);
    }

    #[test]
    fn duplicate_classification_id_is_rejected() {
        let mut graph = sample_graph();
        let dup = classification("city:0110", "city", "0110");
        assert_eq!(
            graph.add_classification(dup),
            Err(GraphError::DuplicateClassification("city:0110".to_owned()))
        );
    }
}
