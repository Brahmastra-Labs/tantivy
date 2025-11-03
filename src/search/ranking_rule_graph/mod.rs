use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::core::Searcher;
use crate::search::query_graph::QueryGraph;
use crate::DocAddress;

pub mod typo_graph;

pub use typo_graph::TypoGraph;

/// A graph built from a QueryGraph where edges have costs and conditions.
///
/// This structure allows ranking rules to find paths through the query
/// with specific costs. For example, the typo rule can find all paths
/// with exactly 0 typos, then all paths with exactly 1 typo, etc.
pub struct RankingRuleGraph<G: RankingRuleGraphTrait> {
    /// Reference to the query being processed
    pub query_graph: QueryGraph,
    /// Edges in this graph (with costs and conditions)
    pub edges: Vec<Edge<G::Condition>>,
    /// Cache for resolved conditions (condition -> document IDs)
    pub condition_cache: HashMap<G::Condition, HashSet<DocAddress>>,
    /// The universe of documents we're searching within
    pub universe: HashSet<DocAddress>,
}

/// An edge in the ranking rule graph
#[derive(Debug, Clone)]
pub struct Edge<Condition> {
    /// Cost of traversing this edge (e.g., typo count)
    pub cost: u32,
    /// Condition that must be satisfied (maps to documents)
    pub condition: Condition,
}

/// Trait for building a specific ranking rule graph.
///
/// Each ranking rule (typo, proximity, etc.) implements this trait
/// to define how to build edges and resolve conditions.
pub trait RankingRuleGraphTrait {
    /// The condition type for this graph (e.g., TypoCondition)
    type Condition: Clone + Eq + Hash;

    /// Build edges for a query term.
    ///
    /// Returns a vector of (cost, condition) pairs.
    /// For example, typo graph returns:
    /// - (0, TypoCondition { term, nbr_typos: 0 })
    /// - (1, TypoCondition { term, nbr_typos: 1 })
    /// - (2, TypoCondition { term, nbr_typos: 2 })
    fn build_edges(
        searcher: &Searcher,
        term: &crate::schema::Term,
    ) -> crate::Result<Vec<(u32, Self::Condition)>>;

    /// Resolve a condition to document IDs.
    ///
    /// This executes the actual search (e.g., FuzzyTermQuery) and
    /// returns the matching documents intersected with the universe.
    fn resolve_condition(
        searcher: &Searcher,
        condition: &Self::Condition,
        universe: &HashSet<DocAddress>,
    ) -> crate::Result<HashSet<DocAddress>>;
}

impl<G: RankingRuleGraphTrait> RankingRuleGraph<G> {
    /// Build a ranking rule graph from a query graph.
    pub fn build(
        searcher: &Searcher,
        query_graph: &QueryGraph,
        universe: &HashSet<DocAddress>,
    ) -> crate::Result<Self> {
        let mut edges = Vec::new();

        // Build edges for each term in the query
        for located_term in query_graph.all_terms() {
            let term_edges = G::build_edges(searcher, &located_term.term)?;
            for (cost, condition) in term_edges {
                edges.push(Edge { cost, condition });
            }
        }

        Ok(RankingRuleGraph {
            query_graph: query_graph.clone(),
            edges,
            condition_cache: HashMap::new(),
            universe: universe.clone(),
        })
    }

    /// Get documents matching all conditions at a specific total cost.
    ///
    /// For a single-term query, this is straightforward: return docs
    /// matching the condition with the target cost.
    ///
    /// For multi-term queries, we need to find combinations of conditions
    /// where the sum of costs equals the target. This is more complex and
    /// will be implemented incrementally.
    pub fn get_documents_for_cost(
        &mut self,
        searcher: &Searcher,
        target_cost: u32,
    ) -> crate::Result<HashSet<DocAddress>> {
        // Simple implementation for single-term queries
        if self.query_graph.term_count() == 1 {
            // Find the edge with the target cost
            let matching_edge = self
                .edges
                .iter()
                .find(|edge| edge.cost == target_cost);

            if let Some(edge) = matching_edge {
                // Check cache first
                if let Some(cached) = self.condition_cache.get(&edge.condition) {
                    return Ok(cached.clone());
                }

                // Resolve condition
                let docs = G::resolve_condition(searcher, &edge.condition, &self.universe)?;
                self.condition_cache
                    .insert(edge.condition.clone(), docs.clone());
                Ok(docs)
            } else {
                Ok(HashSet::new())
            }
        } else {
            // For multi-term queries, we need to find all combinations of edges
            // where the sum of costs equals target_cost.
            // For now, implement a simple AND of all terms at the same cost level.
            // This is a simplification - full implementation would enumerate all
            // cost combinations.

            let terms = &self.query_graph.terms;
            let mut result: Option<HashSet<DocAddress>> = None;

            for (term_idx, _term) in terms.iter().enumerate() {
                // Find edges for this term with cost <= target_cost
                let term_edges: Vec<_> = self
                    .edges
                    .iter()
                    .skip(term_idx * 3) // Assume 3 edges per term (0, 1, 2 typos)
                    .take(3)
                    .collect();

                // Use the edge with cost closest to target (but not exceeding it)
                let best_edge = term_edges
                    .iter()
                    .filter(|e| e.cost <= target_cost)
                    .max_by_key(|e| e.cost);

                if let Some(edge) = best_edge {
                    // Resolve this condition
                    let docs = if let Some(cached) = self.condition_cache.get(&edge.condition) {
                        cached.clone()
                    } else {
                        let docs = G::resolve_condition(searcher, &edge.condition, &self.universe)?;
                        self.condition_cache
                            .insert(edge.condition.clone(), docs.clone());
                        docs
                    };

                    // Intersect with previous results
                    result = Some(match result {
                        None => docs,
                        Some(prev) => prev.intersection(&docs).cloned().collect(),
                    });
                }
            }

            Ok(result.unwrap_or_else(HashSet::new))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_edge_creation() {
        let edge: Edge<u32> = Edge {
            cost: 1,
            condition: 42,
        };
        assert_eq!(edge.cost, 1);
        assert_eq!(edge.condition, 42);
    }
}
