use std::collections::HashSet;

use crate::core::Searcher;
use crate::search::ranking_rules::BoxRankingRule;
use crate::search::score_details::ScoreDetails;
use crate::DocAddress;

/// Output from bucket sort search
#[derive(Debug, Clone)]
pub struct BucketSortOutput {
    /// Document addresses in ranked order
    pub doc_addresses: Vec<DocAddress>,
    /// Score details for each document (vector of ScoreDetails per doc)
    pub scores: Vec<Vec<ScoreDetails>>,
}

/// Main bucket sort algorithm.
///
/// Iterates through ranking rules, generating buckets lazily.
/// Documents from better buckets ALWAYS rank higher than documents
/// from worse buckets, regardless of any other factors.
///
/// # Arguments
/// * `searcher` - Index searcher
/// * `query` - Query to execute (usually a QueryGraph)
/// * `ranking_rules` - Ordered list of ranking rules to apply
/// * `universe` - Document IDs to search within
/// * `from` - Offset for pagination
/// * `limit` - Maximum number of results to return
///
/// # Algorithm
///
/// Uses a stack-based approach to iterate through ranking rules:
///
/// 1. Start with the first ranking rule and the full universe
/// 2. Get next bucket from current rule
/// 3. If we're at the last rule, add documents to results
/// 4. Otherwise, descend to next rule with bucket as new universe
/// 5. When a rule is exhausted, backtrack to parent rule
/// 6. Continue until we have enough results or all rules exhausted
pub fn bucket_sort<Q>(
    searcher: &Searcher,
    query: Q,
    mut ranking_rules: Vec<BoxRankingRule<Q>>,
    universe: &HashSet<DocAddress>,
    from: usize,
    limit: usize,
) -> crate::Result<BucketSortOutput>
where
    Q: Clone,
{
    if ranking_rules.is_empty() {
        // No ranking rules - just return documents from universe
        let doc_addresses: Vec<DocAddress> = universe
            .iter()
            .skip(from)
            .take(limit)
            .cloned()
            .collect();

        return Ok(BucketSortOutput {
            doc_addresses,
            scores: vec![],
        });
    }

    let mut results = Vec::new();
    let mut result_scores = Vec::new();

    // Stack of ranking rules (current index in stack)
    let mut cur_rule_idx = 0;

    // Universe for each ranking rule level
    let mut universes = vec![HashSet::new(); ranking_rules.len()];
    universes[0] = universe.clone();

    // Score accumulated so far at each level
    let mut rule_scores: Vec<ScoreDetails> = Vec::new();

    // Current query at each level
    let mut queries = vec![query.clone(); ranking_rules.len()];

    // Start first ranking rule
    ranking_rules[0].start_iteration(searcher, &queries[0], &universes[0])?;

    loop {
        // Check if we have enough results
        if results.len() >= from + limit {
            break;
        }

        // Get next bucket from current ranking rule
        let bucket = match ranking_rules[cur_rule_idx].next_bucket(searcher)? {
            Some(b) => b,
            None => {
                // This rule is exhausted, go back to parent
                ranking_rules[cur_rule_idx].end_iteration();

                if cur_rule_idx == 0 {
                    // No more results possible
                    break;
                }

                // Pop score and go back up
                if !rule_scores.is_empty() {
                    rule_scores.pop();
                }
                cur_rule_idx -= 1;
                continue;
            }
        };

        // Update universe for current level (remove used candidates)
        universes[cur_rule_idx] = universes[cur_rule_idx]
            .difference(&bucket.candidates)
            .cloned()
            .collect();

        // Add score for this bucket
        rule_scores.push(bucket.score);

        // Update query for next level
        if cur_rule_idx + 1 < queries.len() {
            queries[cur_rule_idx + 1] = bucket.query;
        }

        // Are we at the last ranking rule?
        if cur_rule_idx == ranking_rules.len() - 1 {
            // Yes - add documents to results
            for doc_addr in bucket.candidates.iter() {
                if results.len() >= from + limit {
                    break;
                }

                if results.len() >= from {
                    // Past offset, add to results
                    results.push(*doc_addr);
                    result_scores.push(rule_scores.clone());
                }
            }

            // Pop score and continue with current rule
            if !rule_scores.is_empty() {
                rule_scores.pop();
            }
        } else {
            // No - descend to next ranking rule
            cur_rule_idx += 1;
            universes[cur_rule_idx] = bucket.candidates.clone();

            ranking_rules[cur_rule_idx].start_iteration(
                searcher,
                &queries[cur_rule_idx],
                &universes[cur_rule_idx],
            )?;
        }
    }

    // Clean up any active ranking rules
    while cur_rule_idx > 0 {
        ranking_rules[cur_rule_idx].end_iteration();
        cur_rule_idx -= 1;
    }
    ranking_rules[0].end_iteration();

    Ok(BucketSortOutput {
        doc_addresses: results,
        scores: result_scores,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bucket_sort_no_rules() -> crate::Result<()> {
        use crate::schema::{Schema, TEXT};
        use crate::{doc, Index, IndexWriter};

        // Create index
        let mut schema_builder = Schema::builder();
        let field = schema_builder.add_text_field("title", TEXT);
        let schema = schema_builder.build();
        let index = Index::create_in_ram(schema);

        let mut writer: IndexWriter = index.writer_for_tests()?;
        writer.add_document(doc!(field => "test"))?;
        writer.commit()?;

        let reader = index.reader()?;
        let searcher = reader.searcher();

        // Create universe
        let mut universe = HashSet::new();
        universe.insert(DocAddress::new(0, 0));

        // Run bucket sort with no ranking rules
        let ranking_rules: Vec<BoxRankingRule<()>> = vec![];
        let results = bucket_sort(&searcher, (), ranking_rules, &universe, 0, 10)?;

        assert_eq!(results.doc_addresses.len(), 1);

        Ok(())
    }
}
