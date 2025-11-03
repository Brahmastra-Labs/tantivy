use std::collections::HashSet;

use crate::core::Searcher;
use crate::search::query_graph::QueryGraph;
use crate::search::ranking_rule_graph::{RankingRuleGraph, TypoGraph};
use crate::search::ranking_rules::{RankingRule, RankingRuleOutput};
use crate::search::score_details::{ScoreDetails, Typo};
use crate::DocAddress;

/// Ranking rule that separates documents by typo count.
///
/// This fixes issue #563 by ensuring:
/// - Bucket 0: All documents with 0 typos (exact matches) come first
/// - Bucket 1: All documents with 1 typo come second
/// - Bucket 2: All documents with 2 typos come last
///
/// Documents in Bucket 0 ALWAYS rank higher than Bucket 1,
/// which ALWAYS rank higher than Bucket 2, regardless of any
/// other factors like BM25 score.
pub struct TypoRule {
    /// The ranking rule graph for typo-based search
    graph: Option<RankingRuleGraph<TypoGraph>>,
    /// Current typo cost being processed (0, 1, or 2)
    current_cost: u32,
    /// Maximum typo cost to consider
    max_cost: u32,
}

impl TypoRule {
    /// Create a new typo rule with a maximum typo distance.
    ///
    /// # Arguments
    /// * `max_typos` - Maximum number of typos to allow (typically 2)
    pub fn new(max_typos: u8) -> Self {
        TypoRule {
            graph: None,
            current_cost: 0,
            max_cost: max_typos as u32,
        }
    }
}

impl RankingRule<QueryGraph> for TypoRule {
    fn id(&self) -> &str {
        "typo"
    }

    fn start_iteration(
        &mut self,
        searcher: &Searcher,
        query: &QueryGraph,
        universe: &HashSet<DocAddress>,
    ) -> crate::Result<()> {
        // Build the ranking rule graph from the query graph
        self.graph = Some(RankingRuleGraph::<TypoGraph>::build(
            searcher,
            query,
            universe,
        )?);
        self.current_cost = 0;

        Ok(())
    }

    fn next_bucket(&mut self, searcher: &Searcher) -> crate::Result<Option<RankingRuleOutput<QueryGraph>>> {
        let graph = match &mut self.graph {
            Some(g) => g,
            None => return Ok(None),
        };

        // Iterate through costs: 0, 1, 2, ...
        while self.current_cost <= self.max_cost {
            // Get all documents matching at this cost level
            let candidates = graph.get_documents_for_cost(searcher, self.current_cost)?;

            if candidates.is_empty() {
                // No documents at this cost level, try next
                self.current_cost += 1;
                continue;
            }

            // Found a non-empty bucket!
            let score = ScoreDetails::Typo(Typo {
                typo_count: self.current_cost as u8,
                max_typo_count: self.max_cost as u8,
            });

            let query = graph.query_graph.clone();

            // Move to next cost for next call
            self.current_cost += 1;

            return Ok(Some(RankingRuleOutput {
                candidates,
                score,
                query,
            }));
        }

        // Exhausted all cost levels
        Ok(None)
    }

    fn end_iteration(&mut self) {
        self.graph = None;
        self.current_cost = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Schema, TEXT};
    use crate::{doc, Index, IndexWriter};

    #[test]
    fn test_typo_rule_basic() -> crate::Result<()> {
        // Create index with test documents
        let mut schema_builder = Schema::builder();
        let field = schema_builder.add_text_field("title", TEXT);
        let schema = schema_builder.build();
        let index = Index::create_in_ram(schema);

        let mut writer: IndexWriter = index.writer_for_tests()?;
        writer.add_document(doc!(field => "bluetooth"))?;
        writer.add_document(doc!(field => "blutooth"))?; // 1 typo
        writer.add_document(doc!(field => "bluetooh"))?; // 1 typo (different)
        writer.commit()?;

        let reader = index.reader()?;
        let searcher = reader.searcher();

        // Build query graph
        let query = QueryGraph::from_query_string("bluetooth", field);

        // Create universe (all documents)
        let mut universe = HashSet::new();
        for segment_reader in searcher.segment_readers() {
            for doc_id in 0..segment_reader.max_doc() {
                universe.insert(DocAddress::new(0, doc_id));
            }
        }

        // Create and run typo rule
        let mut typo_rule = TypoRule::new(2);
        typo_rule.start_iteration(&searcher, &query, &universe)?;

        // First bucket should be exact matches (0 typos)
        let bucket0 = typo_rule.next_bucket(&searcher)?;
        assert!(bucket0.is_some());
        let bucket0 = bucket0.unwrap();

        match bucket0.score {
            ScoreDetails::Typo(ref t) => {
                assert_eq!(t.typo_count, 0);
            }
            _ => panic!("Expected Typo score details"),
        }

        // Should have at least one document
        assert!(!bucket0.candidates.is_empty());

        // Second bucket should be 1-typo matches
        let bucket1 = typo_rule.next_bucket(&searcher)?;
        if let Some(bucket1) = bucket1 {
            match bucket1.score {
                ScoreDetails::Typo(ref t) => {
                    assert_eq!(t.typo_count, 1);
                }
                _ => panic!("Expected Typo score details"),
            }
        }

        typo_rule.end_iteration();

        Ok(())
    }

    #[test]
    fn test_typo_rule_id() {
        let rule = TypoRule::new(2);
        assert_eq!(rule.id(), "typo");
    }
}
