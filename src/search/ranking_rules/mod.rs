use std::collections::HashSet;

use crate::core::Searcher;
use crate::search::score_details::ScoreDetails;
use crate::DocAddress;

pub mod typo;

/// Output from a ranking rule's next_bucket call
pub struct RankingRuleOutput<Q> {
    /// Document IDs in this bucket (all considered equal under this rule)
    pub candidates: HashSet<DocAddress>,
    /// Score metadata for this bucket
    pub score: ScoreDetails,
    /// Potentially refined query for child ranking rules
    pub query: Q,
}

/// A ranking rule that can partition documents into ordered buckets.
///
/// The ranking rule is like an iterator that produces buckets in order
/// from best to worst. Each bucket contains documents that are considered
/// equivalent under this specific ranking criterion.
///
/// Example: TypoRule produces:
/// - Bucket 0: all documents with 0 typos (best)
/// - Bucket 1: all documents with 1 typo
/// - Bucket 2: all documents with 2 typos (worst)
pub trait RankingRule<Q>: Send + Sync {
    /// Unique identifier for this rule (e.g., "typo", "words", "proximity")
    fn id(&self) -> &str;

    /// Initialize iteration over buckets.
    ///
    /// # Arguments
    /// * `searcher` - Index searcher for executing queries
    /// * `query` - Current query (may be refined from parent rule)
    /// * `universe` - Document IDs to consider (from parent bucket)
    fn start_iteration(
        &mut self,
        searcher: &Searcher,
        query: &Q,
        universe: &HashSet<DocAddress>,
    ) -> crate::Result<()>;

    /// Get the next bucket of documents.
    ///
    /// Returns `None` when no more buckets are available.
    /// Buckets MUST be returned in order from best to worst.
    ///
    /// The documents in the returned bucket should be removed from the
    /// universe for subsequent iterations.
    fn next_bucket(&mut self, searcher: &Searcher) -> crate::Result<Option<RankingRuleOutput<Q>>>;

    /// Finish iteration and clean up.
    ///
    /// Called when:
    /// - We have enough results (no more buckets needed)
    /// - The rule is exhausted (next_bucket returned None)
    /// - We're backtracking to a parent rule
    fn end_iteration(&mut self);
}

/// Type alias for boxed ranking rules
pub type BoxRankingRule<Q> = Box<dyn RankingRule<Q>>;
