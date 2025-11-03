use std::collections::HashSet;

use crate::collector::DocSetCollector;
use crate::core::Searcher;
use crate::query::{FuzzyTermQuery, Query, TermQuery};
use crate::schema::{IndexRecordOption, Term};
use crate::search::ranking_rule_graph::RankingRuleGraphTrait;
use crate::DocAddress;

/// Graph implementation for typo-based ranking.
///
/// Creates 3 edges for each term:
/// - Cost 0: Exact match only
/// - Cost 1: Fuzzy match with distance 1
/// - Cost 2: Fuzzy match with distance 2
pub struct TypoGraph;

/// Condition representing a term match with a specific typo count
#[derive(Clone, Eq, PartialEq, Hash, Debug)]
pub struct TypoCondition {
    pub term: Term,
    pub nbr_typos: u8,
}

impl RankingRuleGraphTrait for TypoGraph {
    type Condition = TypoCondition;

    fn build_edges(
        _searcher: &Searcher,
        term: &Term,
    ) -> crate::Result<Vec<(u32, Self::Condition)>> {
        // Create 3 edges for each typo level
        let mut edges = Vec::with_capacity(3);

        for nbr_typos in 0..=2 {
            edges.push((
                nbr_typos as u32, // Cost = typo count
                TypoCondition {
                    term: term.clone(),
                    nbr_typos,
                },
            ));
        }

        Ok(edges)
    }

    fn resolve_condition(
        searcher: &Searcher,
        condition: &Self::Condition,
        universe: &HashSet<DocAddress>,
    ) -> crate::Result<HashSet<DocAddress>> {
        // Build appropriate query for this typo level
        let query: Box<dyn Query> = match condition.nbr_typos {
            0 => {
                // Exact match only - use TermQuery
                Box::new(TermQuery::new(
                    condition.term.clone(),
                    IndexRecordOption::Basic,
                ))
            }
            1 => {
                // Fuzzy with distance 1
                Box::new(FuzzyTermQuery::new(condition.term.clone(), 1, true))
            }
            2 => {
                // Fuzzy with distance 2
                Box::new(FuzzyTermQuery::new(condition.term.clone(), 2, true))
            }
            _ => unreachable!("Typo count should be 0, 1, or 2"),
        };

        // Execute query to get matching documents
        let doc_set: HashSet<DocAddress> = searcher.search(&query, &DocSetCollector)?;

        // Intersect with universe
        Ok(doc_set.intersection(universe).cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_typo_condition_equality() {
        let mut schema_builder = crate::schema::Schema::builder();
        let field = schema_builder.add_text_field("title", crate::schema::TEXT);
        let _schema = schema_builder.build();

        let cond1 = TypoCondition {
            term: Term::from_field_text(field, "test"),
            nbr_typos: 1,
        };

        let cond2 = TypoCondition {
            term: Term::from_field_text(field, "test"),
            nbr_typos: 1,
        };

        assert_eq!(cond1, cond2);
    }

    #[test]
    fn test_build_edges() {
        let mut schema_builder = crate::schema::Schema::builder();
        let field = schema_builder.add_text_field("title", crate::schema::TEXT);
        let schema = schema_builder.build();
        let index = crate::Index::create_in_ram(schema);
        let reader = index.reader().unwrap();
        let searcher = reader.searcher();

        let term = Term::from_field_text(field, "test");
        let edges = TypoGraph::build_edges(&searcher, &term).unwrap();

        assert_eq!(edges.len(), 3);
        assert_eq!(edges[0].0, 0); // Cost 0 for exact
        assert_eq!(edges[1].0, 1); // Cost 1 for 1 typo
        assert_eq!(edges[2].0, 2); // Cost 2 for 2 typos
    }
}
