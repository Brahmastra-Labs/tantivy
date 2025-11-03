//! Bucket sort search implementation for lexicographic ranking.
//!
//! This module provides an alternative search approach where documents are
//! ranked using lexicographic comparison of multiple criteria, rather than
//! a single combined score.
//!
//! # Key Difference from Traditional Search
//!
//! Traditional Tantivy search (using `TopDocs` collector):
//! - Combines all scoring factors into one number
//! - "Bluetooth Headphones" (exact) and "Blutooth Speaker" (typo) might get same score
//! - Ranking can be unpredictable
//!
//! Bucket sort search:
//! - Separates documents into strict priority buckets
//! - Exact matches ALWAYS rank higher than typo matches
//! - Predictable, intuitive ranking
//!
//! # Example
//!
//! ```no_run
//! use tantivy::Index;
//! use tantivy::search::{TypoRule, bucket_sort, QueryGraph};
//! use std::collections::HashSet;
//!
//! # fn example() -> tantivy::Result<()> {
//! # let index = Index::create_in_ram(tantivy::schema::Schema::builder().build());
//! # let reader = index.reader()?;
//! let searcher = reader.searcher();
//!
//! // Build query
//! # let field = tantivy::schema::Field::from_field_id(0);
//! let query = QueryGraph::from_query_string("bluetooth", field);
//!
//! // Create ranking rules
//! let ranking_rules = vec![
//!     Box::new(TypoRule::new(2)) as Box<dyn tantivy::search::RankingRule<QueryGraph>>,
//! ];
//!
//! // Create universe (all docs)
//! let mut universe = HashSet::new();
//! for segment_reader in searcher.segment_readers() {
//!     for doc_id in 0..segment_reader.max_doc() {
//!         universe.insert(tantivy::DocAddress::new(0, doc_id));
//!     }
//! }
//!
//! // Execute bucket sort
//! let results = bucket_sort(
//!     &searcher,
//!     query,
//!     ranking_rules,
//!     &universe,
//!     0,  // offset
//!     20, // limit
//! )?;
//!
//! // Exact matches come first, typos come after
//! for (doc_addr, scores) in results.doc_addresses.iter().zip(&results.scores) {
//!     println!("Doc: {:?}, Scores: {:?}", doc_addr, scores);
//! }
//! # Ok(())
//! # }
//! ```

mod bucket_sort;
mod query_graph;
mod ranking_rule_graph;
mod ranking_rules;
mod score_details;

// Re-export main types
pub use bucket_sort::{bucket_sort, BucketSortOutput};
pub use query_graph::{LocatedQueryTerm, QueryGraph};
pub use ranking_rules::{
    typo::TypoRule, BoxRankingRule, RankingRule, RankingRuleOutput,
};
pub use score_details::{
    Attribute, Exactness, Proximity, ScoreDetails, Sort, Typo, Words,
};
