# Bucket Sort Specification for Tantivy

**Date:** 2025-01-02
**Purpose:** Technical specification for implementing MeiliSearch-style bucket sort ranking in Tantivy
**Status:** Design Document

---

## Table of Contents

1. [Overview](#overview)
2. [Current State vs. Target State](#current-state-vs-target-state)
3. [Core Concepts](#core-concepts)
4. [Architecture](#architecture)
5. [Implementation Requirements](#implementation-requirements)
6. [**Detailed File Changes**](#detailed-file-changes) ⭐ **NEW**
7. [API Design](#api-design)
8. [Data Structures](#data-structures)
9. [Algorithms](#algorithms)
10. [Performance Optimizations](#performance-optimizations)
11. [Migration Path](#migration-path)

---

## Overview

### What is Bucket Sort?

Bucket sort is a ranking approach where documents are **iteratively sorted into buckets by multiple criteria in strict hierarchical order**, rather than calculating a single combined score.

**Key Principle:** Documents in Bucket A **always rank higher** than documents in Bucket B, regardless of any other factors, if A comes from a higher-priority ranking rule.

### Why Implement This?

**Current Tantivy Problem:**
```rust
// Search "bluetooth"
"Bluetooth Headphones" (exact) → BM25 score: 5.2
"Blutooth Speaker" (1 typo)    → BM25 score: 5.2  // SAME SCORE! ❌
```

**With Bucket Sort:**
```rust
// Search "bluetooth"
Bucket 0 (exact matches):  ["Bluetooth Headphones"]     ← Returned first
Bucket 1 (1-typo matches): ["Blutooth Speaker"]         ← Returned after all exact
```

---

## Current State vs. Target State

### Current Tantivy (0.25.0)

```rust
// Single-pass scoring
let query = FuzzyTermQuery::new(term, 2, true);
let top_docs = searcher.search(&query, &TopDocs::with_limit(20))?;

// Problem: All fuzzy matches get score = 1.0
// From src/query/automaton_weight.rs:
Box::new(ConstScorer::new(doc_bitset, boost))  // ← All docs score equally
```

**Limitations:**
- ❌ No typo penalty in scoring
- ❌ No way to prioritize exact over fuzzy
- ❌ No multi-criteria ranking hierarchy
- ❌ Boolean queries combine scores via addition (not lexicographic)

### Target State (MeiliSearch-style)

```rust
// Multi-pass bucket iteration
let ranking_rules = vec![
    Box::new(WordsRule),      // 1. Match all query words
    Box::new(TypoRule),       // 2. Minimize typos
    Box::new(ProximityRule),  // 3. Words close together
    Box::new(AttributeRule),  // 4. Match in name > description
    Box::new(ExactnessRule),  // 5. Exact word > prefix
    Box::new(SortRule),       // 6. Custom sort (price, rating)
];

let results = bucket_sort(searcher, query, ranking_rules, limit)?;

// Each rule produces buckets in order of quality
// Documents from better buckets ALWAYS rank higher
```

**Benefits:**
- ✅ Exact matches always beat typos
- ✅ Predictable, intuitive ranking
- ✅ Lazy evaluation (only generate needed buckets)
- ✅ Composable ranking rules
- ✅ Performance optimization opportunities

---

## Core Concepts

### 1. Ranking Rule

A **ranking rule** is a criterion that can partition a set of documents into ordered buckets.

```rust
trait RankingRule {
    /// Start iterating over buckets for the given universe
    fn start_iteration(&mut self, universe: &RoaringBitmap, query: &Query);

    /// Return the next bucket (better to worse)
    fn next_bucket(&mut self) -> Option<RankingRuleOutput>;

    /// Finish iteration
    fn end_iteration(&mut self);
}
```

**Example:** Typo Rule
- Bucket 0: All documents with 0 typos (best)
- Bucket 1: All documents with 1 typo
- Bucket 2: All documents with 2 typos (worst)

### 2. Bucket

A **bucket** is a set of document IDs that are considered equivalent under the current ranking rule, plus metadata for refinement.

```rust
struct RankingRuleOutput {
    candidates: RoaringBitmap,  // Document IDs in this bucket
    score: ScoreDetails,         // Score metadata for this bucket
    query: Query,                // Potentially refined query for next rule
}
```

### 3. Hierarchical Refinement

When a bucket is produced by Rule N, it becomes the **universe** for Rule N+1.

```
Universe: 10,000 docs
  │
  ├─ Words Rule produces Bucket A: 2,000 docs (2 words matched)
  │   │
  │   └─ Typo Rule operates on just these 2,000 docs
  │       ├─ Bucket A1: 800 docs (0 typos)
  │       │   │
  │       │   └─ Proximity Rule operates on just these 800 docs
  │       │       ├─ Bucket A1a: 200 docs (adjacent words)
  │       │       └─ Bucket A1b: 600 docs (words apart)
  │       │
  │       └─ Bucket A2: 1,200 docs (1 typo)
  │
  └─ Words Rule produces Bucket B: 5,000 docs (1 word matched)
      └─ ...
```

**Key:** ALL documents from Bucket A1a rank higher than ALL documents from Bucket A1b, which rank higher than ALL from A2, etc.

### 4. Lexicographic Ordering

Results are ordered by comparing score tuples lexicographically:

```rust
// Score tuple: (words, typos, proximity, attribute, exactness)
Doc1: (2, 0, 1, 0, 1)  // 2 words, 0 typos, adjacent, name field, exact
Doc2: (2, 0, 1, 1, 0)  // 2 words, 0 typos, adjacent, description, prefix
Doc3: (2, 1, 0, 0, 1)  // 2 words, 1 typo, exact proximity, name, exact

// Comparison (left to right):
// Doc1 vs Doc2: 2==2, 0==0, 1==1, 0<1 → Doc1 wins (name > description)
// Doc1 vs Doc3: 2==2, 0<1 → Doc1 wins (0 typos > 1 typo)
// Doc2 vs Doc3: 2==2, 0<1 → Doc2 wins (0 typos > 1 typo)

// Result order: Doc1, Doc2, Doc3
```

---

## Architecture

### Component Overview

```
┌─────────────────────────────────────────────────────────────┐
│                      User Query Layer                        │
│  "bluetooth speaker" + filters + limit                       │
└───────────────────────────┬─────────────────────────────────┘
                            │
                            ▼
┌─────────────────────────────────────────────────────────────┐
│                    Query Graph Builder                       │
│  Tokenize → Synonyms → Build graph of query terms            │
│  Output: QueryGraph with nodes and edges                     │
└───────────────────────────┬─────────────────────────────────┘
                            │
                            ▼
┌─────────────────────────────────────────────────────────────┐
│                    Bucket Sort Orchestrator                  │
│  - Manages ranking rule stack                                │
│  - Coordinates bucket iteration                              │
│  - Handles universe refinement                               │
└───────────────────────────┬─────────────────────────────────┘
                            │
          ┌─────────────────┼─────────────────┐
          │                 │                 │
          ▼                 ▼                 ▼
    ┌──────────┐      ┌──────────┐     ┌──────────┐
    │  Words   │      │   Typo   │     │Proximity │  ← Ranking Rules
    │  Rule    │      │   Rule   │     │  Rule    │
    └──────────┘      └──────────┘     └──────────┘
          │                 │                 │
          │                 │                 │
          └─────────────────┼─────────────────┘
                            │
                            ▼
                  ┌───────────────────┐
                  │  Ranking Rule     │
                  │  Graph            │
                  │  - Nodes (terms)  │
                  │  - Edges (costs)  │
                  │  - Conditions     │
                  └─────────┬─────────┘
                            │
                            ▼
                  ┌───────────────────┐
                  │  Path Visitor     │
                  │  - Find paths     │
                  │  - By cost        │
                  │  - DFS + pruning  │
                  └─────────┬─────────┘
                            │
                            ▼
                  ┌───────────────────┐
                  │  Condition        │
                  │  Resolver         │
                  │  - Get doc IDs    │
                  │  - From index     │
                  └─────────┬─────────┘
                            │
                            ▼
                    Buckets (RoaringBitmap)
```

### File Structure (Following MeiliSearch)

```
src/
├── search/
│   ├── bucket_sort/
│   │   ├── mod.rs                    # Main bucket_sort() function
│   │   └── orchestrator.rs           # Manages rule stack iteration
│   │
│   ├── ranking_rules/
│   │   ├── mod.rs                    # RankingRule trait definition
│   │   ├── words.rs                  # Words ranking rule
│   │   ├── typo.rs                   # Typo ranking rule
│   │   ├── proximity.rs              # Proximity ranking rule
│   │   ├── attribute.rs              # Attribute ranking rule (fid)
│   │   ├── exactness.rs              # Exactness ranking rule
│   │   └── sort.rs                   # Custom sort ranking rule
│   │
│   ├── ranking_rule_graph/
│   │   ├── mod.rs                    # RankingRuleGraph structure
│   │   ├── build.rs                  # Graph construction
│   │   ├── path_visitor.rs           # DFS path finding with cost
│   │   ├── dead_ends_cache.rs        # Optimization: avoid dead paths
│   │   └── condition_docids_cache.rs # Cache resolved conditions
│   │
│   ├── query_graph/
│   │   ├── mod.rs                    # QueryGraph structure
│   │   └── build.rs                  # Build from user query
│   │
│   └── score_details.rs              # ScoreDetails enum (metadata)
```

---

## Implementation Requirements

### Phase 1: Core Infrastructure

#### 1.1 Score Details Type

```rust
// src/search/score_details.rs

#[derive(Debug, Clone, PartialEq)]
pub enum ScoreDetails {
    /// Number of words matched out of total query words
    Words(Words),
    /// Number of typos (lower is better)
    Typo(Typo),
    /// Proximity of matched words (lower distance is better)
    Proximity(Proximity),
    /// Which field matched (lower field ID is better)
    Attribute(Attribute),
    /// Exactness of match (exact > prefix)
    Exactness(Exactness),
    /// Custom sort value
    Sort(Sort),
    /// Skipped (when time budget exceeded)
    Skipped,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub matching_words: u32,
    pub max_matching_words: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Typo {
    pub typo_count: u8,  // 0, 1, or 2
    pub max_typo_count: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proximity {
    pub proximity: u8,  // 1 = adjacent, higher = farther apart
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub field_id: u16,  // 0 = highest priority field (e.g., name)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exactness {
    pub exact_words: u32,
    pub max_exact_words: u32,
}

impl ScoreDetails {
    /// Compute global score for ranking score threshold
    /// This is for filtering, NOT for lexicographic comparison
    pub fn global_score(scores: impl Iterator<Item = &ScoreDetails>) -> f64 {
        // Simple implementation: normalize each score to 0.0-1.0 and sum
        scores.map(|s| s.normalized_score()).sum()
    }
}
```

#### 1.2 Ranking Rule Trait

```rust
// src/search/ranking_rules/mod.rs

use roaring::RoaringBitmap;
use crate::query::Query;
use crate::search::score_details::ScoreDetails;

/// Output from a ranking rule's next_bucket call
pub struct RankingRuleOutput<Q> {
    /// Document IDs in this bucket
    pub candidates: RoaringBitmap,
    /// Score metadata for this bucket
    pub score: ScoreDetails,
    /// Refined query for child ranking rules
    pub query: Q,
}

/// A ranking rule that can partition documents into ordered buckets
pub trait RankingRule<Q>: Send + Sync {
    /// Unique identifier for this rule
    fn id(&self) -> &str;

    /// Initialize iteration over buckets
    ///
    /// # Arguments
    /// * `searcher` - Index searcher
    /// * `query` - Current query (may be refined from parent rule)
    /// * `universe` - Document IDs to consider (from parent bucket)
    fn start_iteration(
        &mut self,
        searcher: &Searcher,
        query: &Q,
        universe: &RoaringBitmap,
    ) -> crate::Result<()>;

    /// Get the next bucket of documents
    ///
    /// Returns `None` when no more buckets are available.
    /// Buckets must be returned in order from best to worst.
    fn next_bucket(
        &mut self,
        searcher: &Searcher,
    ) -> crate::Result<Option<RankingRuleOutput<Q>>>;

    /// Finish iteration and clean up
    fn end_iteration(&mut self);
}

pub type BoxRankingRule<Q> = Box<dyn RankingRule<Q>>;
```

#### 1.3 Query Graph

```rust
// src/search/query_graph/mod.rs

use crate::search::interner::{Interner, Interned};

/// A graph representation of the user's query
///
/// Nodes represent query terms (or phrases), edges represent
/// valid sequences of terms.
pub struct QueryGraph {
    /// Interned nodes (query terms)
    pub nodes: Interner<QueryNode>,
    /// Root node (START)
    pub root_node: Interned<QueryNode>,
    /// End node (END)
    pub end_node: Interned<QueryNode>,
}

pub struct QueryNode {
    /// Predecessors of this node
    pub predecessors: SmallBitmap<QueryNode>,
    /// Successors of this node
    pub successors: SmallBitmap<QueryNode>,
    /// Data for this node
    pub data: QueryNodeData,
}

pub enum QueryNodeData {
    /// Start node (no data)
    Start,
    /// End node (no data)
    End,
    /// A query term with potential variants (exact, fuzzy, etc.)
    Term(LocatedQueryTerm),
}

/// A query term with its position in the original query
pub struct LocatedQueryTerm {
    /// The base word
    pub word: String,
    /// Position in original query (0-indexed)
    pub position: u16,
    /// Possible variants
    pub variants: QueryTermVariants,
}

pub struct QueryTermVariants {
    /// Exact match term
    pub exact: Option<Term>,
    /// 1-typo fuzzy matches
    pub one_typo: Vec<Term>,
    /// 2-typo fuzzy matches
    pub two_typo: Vec<Term>,
    /// Prefix matches (for last word)
    pub prefix: Option<Term>,
}
```

### Phase 2: Ranking Rules Implementation

#### 2.1 Typo Ranking Rule

This is the **most critical** rule - it fixes Issue #563.

```rust
// src/search/ranking_rules/typo.rs

use super::{RankingRule, RankingRuleOutput};
use crate::search::ranking_rule_graph::{RankingRuleGraph, TypoGraph};
use crate::search::score_details::ScoreDetails;

pub struct TypoRule {
    /// Current graph of possible query interpretations
    graph: Option<RankingRuleGraph<TypoGraph>>,
    /// Current cost (typo count) being processed
    current_cost: u32,
    /// Maximum cost to consider
    max_cost: u32,
    /// Iterator over paths at current cost
    path_visitor: Option<PathVisitor<TypoGraph>>,
}

impl RankingRule<QueryGraph> for TypoRule {
    fn id(&self) -> &str {
        "typo"
    }

    fn start_iteration(
        &mut self,
        searcher: &Searcher,
        query: &QueryGraph,
        universe: &RoaringBitmap,
    ) -> crate::Result<()> {
        // Build a ranking rule graph from the query graph
        // Each edge has a cost (typo count)
        self.graph = Some(RankingRuleGraph::<TypoGraph>::build(
            searcher,
            query,
            universe,
        )?);

        self.current_cost = 0;
        self.max_cost = self.compute_max_cost(query);

        Ok(())
    }

    fn next_bucket(
        &mut self,
        searcher: &Searcher,
    ) -> crate::Result<Option<RankingRuleOutput<QueryGraph>>> {
        let graph = self.graph.as_ref().unwrap();

        // Iterate through costs: 0, 1, 2, ...
        while self.current_cost <= self.max_cost {
            // Find all paths through the graph with this exact cost
            let paths = graph.find_paths_with_cost(self.current_cost)?;

            if paths.is_empty() {
                self.current_cost += 1;
                continue;
            }

            // Collect all documents matching ANY path at this cost
            let mut candidates = RoaringBitmap::new();
            for path in paths {
                let docids = resolve_path_docids(searcher, &path)?;
                candidates |= docids;
            }

            if candidates.is_empty() {
                self.current_cost += 1;
                continue;
            }

            // Return bucket for this cost level
            let score = ScoreDetails::Typo(Typo {
                typo_count: self.current_cost as u8,
                max_typo_count: self.max_cost as u8,
            });

            self.current_cost += 1;

            return Ok(Some(RankingRuleOutput {
                candidates,
                score,
                query: QueryGraph::clone(), // May be refined
            }));
        }

        Ok(None)
    }

    fn end_iteration(&mut self) {
        self.graph = None;
        self.path_visitor = None;
    }
}

impl TypoRule {
    fn compute_max_cost(&self, query: &QueryGraph) -> u32 {
        // For each term, max typos is 2
        // Total max cost is sum across all terms
        query.terms().len() as u32 * 2
    }
}
```

#### 2.2 Words Ranking Rule

Prioritizes documents matching more query words.

```rust
// src/search/ranking_rules/words.rs

pub struct WordsRule {
    // Similar structure to TypoRule
    // Bucket 0: All query words matched
    // Bucket 1: N-1 words matched
    // Bucket 2: N-2 words matched
    // etc.
}

impl RankingRule<QueryGraph> for WordsRule {
    fn id(&self) -> &str {
        "words"
    }

    fn next_bucket(&mut self, searcher: &Searcher)
        -> crate::Result<Option<RankingRuleOutput<QueryGraph>>>
    {
        // Return buckets in order of decreasing word count
        // Use graph traversal to find all combinations
    }
}
```

#### 2.3 Proximity Ranking Rule

Prioritizes documents where matched words appear closer together.

```rust
// src/search/ranking_rules/proximity.rs

pub struct ProximityRule {
    // Bucket 0: All words adjacent (distance = 1)
    // Bucket 1: Max distance = 2
    // Bucket 2: Max distance = 3
    // etc.
}
```

#### 2.4 Attribute (Field) Ranking Rule

Prioritizes matches in more important fields (e.g., name over description).

```rust
// src/search/ranking_rules/attribute.rs

pub struct AttributeRule {
    // Bucket 0: Match in field 0 (highest priority)
    // Bucket 1: Match in field 1
    // etc.
}
```

### Phase 3: Ranking Rule Graph

The graph structure that enables efficient bucket iteration.

```rust
// src/search/ranking_rule_graph/mod.rs

/// A graph built from a QueryGraph where edges have costs
/// and conditions
pub struct RankingRuleGraph<G: RankingRuleGraphTrait> {
    /// The underlying query graph (nodes)
    pub query_graph: QueryGraph,
    /// Store of edges with costs and conditions
    pub edges: Vec<Edge<G::Condition>>,
    /// Adjacency list (node -> edge indices)
    pub edges_of_node: HashMap<Interned<QueryNode>, Vec<usize>>,
}

/// An edge in the ranking rule graph
pub struct Edge<Condition> {
    pub source: Interned<QueryNode>,
    pub dest: Interned<QueryNode>,
    pub cost: u32,
    pub condition: Option<Condition>,
}

/// Trait for building a specific ranking rule graph
pub trait RankingRuleGraphTrait {
    type Condition: Clone + Eq + Hash;

    /// Build edges from source to dest node
    /// Returns (cost, condition) pairs
    fn build_edges(
        searcher: &Searcher,
        source: Option<&QueryNode>,
        dest: &QueryNode,
    ) -> crate::Result<Vec<(u32, Self::Condition)>>;

    /// Resolve a condition to document IDs
    fn resolve_condition(
        searcher: &Searcher,
        condition: &Self::Condition,
        universe: &RoaringBitmap,
    ) -> crate::Result<RoaringBitmap>;
}

/// Typo graph implementation
pub struct TypoGraph;

impl RankingRuleGraphTrait for TypoGraph {
    type Condition = TypoCondition;

    fn build_edges(
        searcher: &Searcher,
        source: Option<&QueryNode>,
        dest: &QueryNode,
    ) -> crate::Result<Vec<(u32, Self::Condition)>> {
        let term = dest.as_term()?;
        let mut edges = vec![];

        // Create 3 edges for 3 typo levels
        for nbr_typos in 0..=2 {
            let condition = TypoCondition {
                term: term.clone(),
                nbr_typos,
            };
            edges.push((nbr_typos as u32, condition));
        }

        Ok(edges)
    }

    fn resolve_condition(
        searcher: &Searcher,
        condition: &Self::Condition,
        universe: &RoaringBitmap,
    ) -> crate::Result<RoaringBitmap> {
        // Build appropriate query for this typo level
        let query: Box<dyn Query> = match condition.nbr_typos {
            0 => {
                // Exact match only
                Box::new(TermQuery::new(
                    condition.term.clone(),
                    IndexRecordOption::WithFreqs,
                ))
            }
            1 => {
                // Fuzzy with distance 1
                Box::new(FuzzyTermQuery::new(
                    condition.term.clone(),
                    1,  // max distance
                    true,
                ))
            }
            2 => {
                // Fuzzy with distance 2
                Box::new(FuzzyTermQuery::new(
                    condition.term.clone(),
                    2,
                    true,
                ))
            }
            _ => unreachable!(),
        };

        // Search and intersect with universe
        let collector = DocSetCollector;
        let docids = searcher.search(&query, &collector)?;
        Ok(&docids & universe)
    }
}

#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TypoCondition {
    pub term: Term,
    pub nbr_typos: u8,
}
```

### Phase 4: Bucket Sort Orchestrator

The main algorithm that coordinates everything.

```rust
// src/search/bucket_sort/mod.rs

pub struct BucketSortOutput {
    pub docids: Vec<DocId>,
    pub scores: Vec<Vec<ScoreDetails>>,
}

pub fn bucket_sort<Q>(
    searcher: &Searcher,
    query: Q,
    ranking_rules: Vec<BoxRankingRule<Q>>,
    universe: &RoaringBitmap,
    from: usize,
    limit: usize,
) -> crate::Result<BucketSortOutput> {
    let mut results = vec![];
    let mut scores = vec![];

    // Stack of ranking rules (current index in stack)
    let mut cur_rule_idx = 0;

    // Universe for each ranking rule level
    let mut universes = vec![RoaringBitmap::new(); ranking_rules.len()];
    universes[0] = universe.clone();

    // Score accumulated so far at each level
    let mut rule_scores: Vec<ScoreDetails> = vec![];

    // Start first ranking rule
    ranking_rules[0].start_iteration(searcher, &query, &universes[0])?;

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
                rule_scores.pop();
                cur_rule_idx -= 1;
                continue;
            }
        };

        // Update universe for current level
        universes[cur_rule_idx] -= &bucket.candidates;

        // Add score for this bucket
        rule_scores.push(bucket.score);

        // Are we at the last ranking rule?
        if cur_rule_idx == ranking_rules.len() - 1 {
            // Yes - add documents to results
            for docid in bucket.candidates.iter().skip(from).take(limit - results.len()) {
                results.push(docid);
                scores.push(rule_scores.clone());
            }

            // Pop score and continue with current rule
            rule_scores.pop();
        } else {
            // No - descend to next ranking rule
            cur_rule_idx += 1;
            universes[cur_rule_idx] = bucket.candidates.clone();

            ranking_rules[cur_rule_idx].start_iteration(
                searcher,
                &bucket.query,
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

    Ok(BucketSortOutput { docids: results, scores })
}
```

---

## Performance Optimizations

### 1. Lazy Evaluation

**Key:** Only generate buckets when needed.

```rust
// Don't do this:
let all_buckets = rule.get_all_buckets()?; // ❌ Expensive!
for bucket in all_buckets.into_iter().take(needed) {
    // ...
}

// Do this:
while results.len() < limit {
    let bucket = rule.next_bucket()?; // ✅ Generate on demand
    // ...
}
```

**Impact:** If you need 20 results and bucket 0 has 100 docs, you never compute bucket 1+.

### 2. Dead Ends Cache

Remember paths through the query graph that led to no results.

```rust
// src/search/ranking_rule_graph/dead_ends_cache.rs

pub struct DeadEndsCache<Condition> {
    // If you took conditions [A, B], then conditions [C, D] are forbidden
    forbidden: HashMap<Vec<Condition>, HashSet<Condition>>,
}

impl<Condition: Eq + Hash> DeadEndsCache<Condition> {
    /// After visiting a path that yielded no results,
    /// mark certain conditions as forbidden
    pub fn forbid_after_prefix(
        &mut self,
        prefix: &[Condition],
        forbidden: Condition,
    ) {
        self.forbidden
            .entry(prefix.to_vec())
            .or_default()
            .insert(forbidden);
    }

    /// Check if a condition is forbidden after a prefix
    pub fn is_forbidden(
        &self,
        prefix: &[Condition],
        condition: &Condition,
    ) -> bool {
        self.forbidden
            .get(prefix)
            .map_or(false, |set| set.contains(condition))
    }
}
```

### 3. Cost-Based Pruning

Precompute possible costs from each node to END.

```rust
// Only traverse paths that can reach the target cost
pub fn find_paths_with_cost(&self, target_cost: u32) -> Vec<Path> {
    let all_costs = self.precompute_costs_to_end();

    // DFS with pruning
    self.dfs(START, target_cost, |node, remaining_cost| {
        // Can this node reach END with exact remaining cost?
        if !all_costs[node].contains(remaining_cost) {
            return None; // ✂️ Prune this branch
        }
        // Continue traversal
        Some(())
    })
}
```

### 4. Condition Caching

Cache resolved conditions to avoid repeated index lookups.

```rust
pub struct ConditionCache<Condition> {
    cache: HashMap<Condition, RoaringBitmap>,
}

impl<Condition: Eq + Hash + Clone> ConditionCache<Condition> {
    pub fn get_or_compute(
        &mut self,
        condition: &Condition,
        compute: impl FnOnce() -> crate::Result<RoaringBitmap>,
    ) -> crate::Result<&RoaringBitmap> {
        if !self.cache.contains_key(condition) {
            let docids = compute()?;
            self.cache.insert(condition.clone(), docids);
        }
        Ok(&self.cache[condition])
    }
}
```

---

## Detailed File Changes

This section provides an **exhaustive guide** to exactly what files need to change, where, and how, based on analysis of the current Tantivy codebase structure.

### Overview of Changes

**Files to Create (New):**
- 16 new files for bucket sort infrastructure

**Files to Modify (Existing):**
- 6 existing files that need changes

**Files to Leave Alone:**
- Most existing files remain unchanged (backward compatible)

---

### NEW FILES TO CREATE

#### 1. Core Bucket Sort Files

##### `src/search/mod.rs` (NEW)
Create new `search` module to house bucket sort implementation.

```rust
// src/search/mod.rs
//! Bucket sort search implementation

mod bucket_sort;
mod score_details;
mod ranking_rules;
mod ranking_rule_graph;
mod query_graph;
mod interner;

pub use bucket_sort::{bucket_sort, BucketSortOutput};
pub use score_details::{ScoreDetails, Words, Typo, Proximity, Attribute, Exactness};
pub use ranking_rules::{RankingRule, RankingRuleOutput, BoxRankingRule};

// Re-export for convenience
pub use ranking_rules::{WordsRule, TypoRule, ProximityRule, AttributeRule, ExactnessRule};
```

**Location**: `src/search/mod.rs`
**Lines**: ~50 lines
**Dependencies**: None (root of new module tree)

---

##### `src/search/score_details.rs` (NEW)
Score metadata for each ranking rule.

```rust
// src/search/score_details.rs
use serde::{Deserialize, Serialize};

/// Metadata about why a document scored the way it did
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ScoreDetails {
    Words(Words),
    Typo(Typo),
    Proximity(Proximity),
    Attribute(Attribute),
    Exactness(Exactness),
    Sort(Sort),
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Words {
    pub matching_words: u32,
    pub max_matching_words: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Typo {
    /// Number of typos (0, 1, or 2)
    pub typo_count: u8,
    pub max_typo_count: u8,
}

// ... other types
```

**Location**: `src/search/score_details.rs`
**Lines**: ~150 lines
**Dependencies**: serde (already in Tantivy)

---

##### `src/search/bucket_sort.rs` (NEW)
Main orchestrator algorithm.

```rust
// src/search/bucket_sort.rs
use roaring::RoaringBitmap;
use crate::core::Searcher;
use crate::search::ranking_rules::{BoxRankingRule, RankingRule};
use crate::search::score_details::ScoreDetails;
use crate::{DocId, Result};

pub struct BucketSortOutput {
    pub docids: Vec<DocId>,
    pub scores: Vec<Vec<ScoreDetails>>,
}

/// Main bucket sort algorithm
///
/// Iterates through ranking rules, generating buckets lazily
pub fn bucket_sort<Q>(
    searcher: &Searcher,
    query: Q,
    ranking_rules: Vec<BoxRankingRule<Q>>,
    universe: &RoaringBitmap,
    from: usize,
    limit: usize,
) -> Result<BucketSortOutput> {
    // Implementation from specification Phase 4
    // ...
}
```

**Location**: `src/search/bucket_sort.rs`
**Lines**: ~400 lines
**Dependencies**: roaring, Searcher, ranking_rules
**Key Algorithm**: Stack-based ranking rule iteration with lazy bucket generation

---

##### `src/search/ranking_rules/mod.rs` (NEW)
Ranking rule trait and implementations.

```rust
// src/search/ranking_rules/mod.rs
use roaring::RoaringBitmap;
use crate::core::Searcher;
use crate::search::score_details::ScoreDetails;
use crate::Result;

pub struct RankingRuleOutput<Q> {
    pub candidates: RoaringBitmap,
    pub score: ScoreDetails,
    pub query: Q,
}

pub trait RankingRule<Q>: Send + Sync {
    fn id(&self) -> &str;

    fn start_iteration(
        &mut self,
        searcher: &Searcher,
        query: &Q,
        universe: &RoaringBitmap,
    ) -> Result<()>;

    fn next_bucket(&mut self, searcher: &Searcher)
        -> Result<Option<RankingRuleOutput<Q>>>;

    fn end_iteration(&mut self);
}

pub type BoxRankingRule<Q> = Box<dyn RankingRule<Q>>;

// Submodules
mod typo;
mod words;
mod proximity;
mod attribute;
mod exactness;

pub use typo::TypoRule;
pub use words::WordsRule;
// ... etc
```

**Location**: `src/search/ranking_rules/mod.rs`
**Lines**: ~100 lines
**Dependencies**: Searcher, RoaringBitmap

---

##### `src/search/ranking_rules/typo.rs` (NEW)
**MOST CRITICAL FILE** - Fixes Issue #563.

```rust
// src/search/ranking_rules/typo.rs
use roaring::RoaringBitmap;
use crate::core::Searcher;
use crate::search::ranking_rules::{RankingRule, RankingRuleOutput};
use crate::search::ranking_rule_graph::{RankingRuleGraph, TypoGraph};
use crate::search::query_graph::QueryGraph;
use crate::search::score_details::{ScoreDetails, Typo};
use crate::Result;

pub struct TypoRule {
    graph: Option<RankingRuleGraph<TypoGraph>>,
    current_cost: u32,
    max_cost: u32,
}

impl RankingRule<QueryGraph> for TypoRule {
    fn id(&self) -> &str {
        "typo"
    }

    fn start_iteration(
        &mut self,
        searcher: &Searcher,
        query: &QueryGraph,
        universe: &RoaringBitmap,
    ) -> Result<()> {
        // Build graph with edges for 0, 1, 2 typos
        self.graph = Some(RankingRuleGraph::<TypoGraph>::build(
            searcher,
            query,
            universe,
        )?);
        self.current_cost = 0;
        Ok(())
    }

    fn next_bucket(&mut self, searcher: &Searcher)
        -> Result<Option<RankingRuleOutput<QueryGraph>>>
    {
        let graph = self.graph.as_ref().unwrap();

        while self.current_cost <= 2 {
            // Find all paths with this typo count
            let paths = graph.find_paths_with_cost(self.current_cost)?;

            if paths.is_empty() {
                self.current_cost += 1;
                continue;
            }

            // Resolve paths to doc IDs
            let mut candidates = RoaringBitmap::new();
            for path in paths {
                candidates |= resolve_path(searcher, &path)?;
            }

            if candidates.is_empty() {
                self.current_cost += 1;
                continue;
            }

            let typo_count = self.current_cost;
            self.current_cost += 1;

            return Ok(Some(RankingRuleOutput {
                candidates,
                score: ScoreDetails::Typo(Typo {
                    typo_count: typo_count as u8,
                    max_typo_count: 2,
                }),
                query: QueryGraph::clone(), // Simplified
            }));
        }

        Ok(None)
    }

    fn end_iteration(&mut self) {
        self.graph = None;
    }
}
```

**Location**: `src/search/ranking_rules/typo.rs`
**Lines**: ~200 lines
**Dependencies**: RankingRuleGraph, QueryGraph, Searcher
**Impact**: **Fixes the core Issue #563** by returning separate buckets for 0, 1, 2 typos

---

##### `src/search/ranking_rule_graph/mod.rs` (NEW)
Graph structure for efficient bucket generation.

```rust
// src/search/ranking_rule_graph/mod.rs
use std::collections::HashMap;
use std::hash::Hash;
use roaring::RoaringBitmap;
use crate::core::Searcher;
use crate::search::query_graph::{QueryGraph, QueryNode};

pub struct RankingRuleGraph<G: RankingRuleGraphTrait> {
    pub query_graph: QueryGraph,
    pub edges: Vec<Edge<G::Condition>>,
    pub edges_of_node: HashMap<QueryNode, Vec<usize>>,
}

pub struct Edge<Condition> {
    pub source: QueryNode,
    pub dest: QueryNode,
    pub cost: u32,
    pub condition: Option<Condition>,
}

pub trait RankingRuleGraphTrait {
    type Condition: Clone + Eq + Hash;

    fn build_edges(
        searcher: &Searcher,
        source: Option<&QueryNode>,
        dest: &QueryNode,
    ) -> crate::Result<Vec<(u32, Self::Condition)>>;

    fn resolve_condition(
        searcher: &Searcher,
        condition: &Self::Condition,
        universe: &RoaringBitmap,
    ) -> crate::Result<RoaringBitmap>;
}

// Implementations
pub mod typo_graph;
pub mod words_graph;
// ...

pub use typo_graph::TypoGraph;
```

**Location**: `src/search/ranking_rule_graph/mod.rs`
**Lines**: ~150 lines
**Dependencies**: QueryGraph, Searcher

---

##### `src/search/ranking_rule_graph/typo_graph.rs` (NEW)
Typo-specific graph building logic.

```rust
// src/search/ranking_rule_graph/typo_graph.rs
use roaring::RoaringBitmap;
use crate::core::Searcher;
use crate::query::{FuzzyTermQuery, TermQuery, Query};
use crate::collector::DocSetCollector;
use crate::schema::IndexRecordOption;
use crate::search::ranking_rule_graph::RankingRuleGraphTrait;
use crate::search::query_graph::QueryNode;

pub struct TypoGraph;

#[derive(Clone, Eq, PartialEq, Hash)]
pub struct TypoCondition {
    pub term: Term,
    pub nbr_typos: u8,
}

impl RankingRuleGraphTrait for TypoGraph {
    type Condition = TypoCondition;

    fn build_edges(
        _searcher: &Searcher,
        _source: Option<&QueryNode>,
        dest: &QueryNode,
    ) -> crate::Result<Vec<(u32, Self::Condition)>> {
        let term = dest.as_term()?;
        let mut edges = vec![];

        // Create 3 edges for each typo level
        for nbr_typos in 0..=2 {
            edges.push((
                nbr_typos as u32,  // Cost = typo count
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
        universe: &RoaringBitmap,
    ) -> crate::Result<RoaringBitmap> {
        // Build appropriate query for this typo level
        let query: Box<dyn Query> = match condition.nbr_typos {
            0 => {
                // Exact match only
                Box::new(TermQuery::new(
                    condition.term.clone(),
                    IndexRecordOption::WithFreqs,
                ))
            }
            1 => {
                // Fuzzy with distance 1
                Box::new(FuzzyTermQuery::new(
                    condition.term.clone(),
                    1,
                    true,
                ))
            }
            2 => {
                // Fuzzy with distance 2
                Box::new(FuzzyTermQuery::new(
                    condition.term.clone(),
                    2,
                    true,
                ))
            }
            _ => unreachable!(),
        };

        // Execute query and intersect with universe
        let collector = DocSetCollector;
        let docids = searcher.search(&query, &collector)?;
        Ok(&docids & universe)
    }
}
```

**Location**: `src/search/ranking_rule_graph/typo_graph.rs`
**Lines**: ~100 lines
**Dependencies**: FuzzyTermQuery, TermQuery, Searcher
**Key Logic**: Creates 3 separate edges (0, 1, 2 typos) instead of one fuzzy edge

---

##### `src/search/query_graph/mod.rs` (NEW)
Query graph representation.

```rust
// src/search/query_graph/mod.rs
use std::collections::HashMap;

pub struct QueryGraph {
    pub nodes: Vec<QueryNode>,
    pub root_node: usize,
    pub end_node: usize,
}

pub struct QueryNode {
    pub data: QueryNodeData,
    pub predecessors: Vec<usize>,
    pub successors: Vec<usize>,
}

pub enum QueryNodeData {
    Start,
    End,
    Term(LocatedQueryTerm),
}

pub struct LocatedQueryTerm {
    pub word: String,
    pub position: u16,
    pub field: Field,
}

impl QueryGraph {
    /// Build a query graph from a user query string
    pub fn from_query_string(
        query: &str,
        field: Field,
    ) -> crate::Result<Self> {
        // Tokenize query
        // Build nodes and edges
        // ...
    }
}
```

**Location**: `src/search/query_graph/mod.rs`
**Lines**: ~200 lines
**Dependencies**: Field, tokenizer

---

##### Additional Supporting Files

**`src/search/interner.rs`** (NEW)
- Interns query terms and conditions to save memory
- ~150 lines

**`src/search/ranking_rules/words.rs`** (NEW)
- Words ranking rule implementation
- ~150 lines

**`src/search/ranking_rules/proximity.rs`** (NEW)
- Proximity ranking rule implementation
- ~200 lines

**`src/search/ranking_rules/attribute.rs`** (NEW)
- Attribute/field ranking rule implementation
- ~100 lines

**`src/search/ranking_rules/exactness.rs`** (NEW)
- Exactness ranking rule implementation
- ~100 lines

**`src/search/ranking_rule_graph/path_visitor.rs`** (NEW)
- DFS path finding with cost constraints
- ~300 lines (complex!)

**`src/search/ranking_rule_graph/dead_ends_cache.rs`** (NEW)
- Optimization: cache failed paths
- ~150 lines

---

### EXISTING FILES TO MODIFY

#### 1. `src/lib.rs` (MODIFY)

**What to change:**
Add the new `search` module to exports.

**Location**: `src/lib.rs`
**Line ~50** (after other module declarations):

```rust
// ADD THIS:
pub mod search;

// Optionally re-export for convenience
pub use search::{
    bucket_sort,
    BucketSortOutput,
    RankingRule,
    TypoRule,
    // ... other ranking rules
};
```

**Impact**: Makes bucket sort API publicly available
**Lines changed**: +10 lines
**Risk**: Low (purely additive)

---

#### 2. `src/core/searcher.rs` (MODIFY)

**What to change:**
Add convenience method for bucket sort.

**Location**: `src/core/searcher.rs`
**After line 236** (after `search_with_executor`):

```rust
/// Performs a bucket sort search (alternative to traditional search)
///
/// This uses lexicographic ranking (exact > typo) instead of
/// combined score ranking.
pub fn bucket_search<Q>(
    &self,
    query: Q,
    ranking_rules: Vec<crate::search::BoxRankingRule<Q>>,
    limit: usize,
) -> crate::Result<crate::search::BucketSortOutput> {
    use crate::search::bucket_sort;
    use roaring::RoaringBitmap;

    // Universe = all alive documents
    let mut universe = RoaringBitmap::new();
    for segment_reader in self.segment_readers() {
        let max_doc = segment_reader.max_doc();
        universe.insert_range(0..max_doc);

        // Remove deleted docs
        if let Some(alive_bitset) = segment_reader.alive_bitset() {
            for doc in 0..max_doc {
                if !alive_bitset.is_alive(doc) {
                    universe.remove(doc);
                }
            }
        }
    }

    bucket_sort(self, query, ranking_rules, &universe, 0, limit)
}
```

**Impact**: Provides high-level API for bucket sort
**Lines changed**: +30 lines
**Risk**: Low (new method, doesn't affect existing)

---

#### 3. `src/query/automaton_weight.rs` (MODIFY - Optional)

**What to change:**
This is the file with the `ConstScorer` issue from #563. We could add a comment explaining why it's this way and pointing to bucket sort as the solution.

**Location**: `src/query/automaton_weight.rs`
**Line 109** (where `ConstScorer::new` is called):

```rust
fn scorer(&self, reader: &SegmentReader, boost: Score) -> crate::Result<Box<dyn Scorer>> {
    let max_doc = reader.max_doc();
    let mut doc_bitset = BitSet::with_max_value(max_doc);
    let inverted_index = reader.inverted_index(self.field)?;
    let term_dict = inverted_index.terms();
    let mut term_stream = self.automaton_stream(term_dict)?;
    while term_stream.advance() {
        let term_info = term_stream.value();
        let mut block_segment_postings = inverted_index
            .read_block_postings_from_terminfo(term_info, IndexRecordOption::Basic)?;
        loop {
            let docs = block_segment_postings.docs();
            if docs.is_empty() {
                break;
            }
            for &doc in docs {
                doc_bitset.insert(doc);
            }
            block_segment_postings.advance();
        }
    }
    let doc_bitset = BitSetDocSet::from(doc_bitset);

    // NOTE: All fuzzy matches get the same score (Issue #563)
    // This is intentional for the traditional collector-based search API.
    // For typo-aware ranking, use the bucket_sort API with TypoRule instead.
    // See: https://github.com/quickwit-oss/tantivy/issues/563
    let const_scorer = ConstScorer::new(doc_bitset, boost);
    Ok(Box::new(const_scorer))
}
```

**Impact**: Documents the limitation, points users to solution
**Lines changed**: +4 lines (comment)
**Risk**: None (comment only)

---

#### 4. `src/query/fuzzy_query.rs` (MODIFY - Optional)

**What to change:**
Add documentation suggesting bucket sort for production use.

**Location**: `src/query/fuzzy_query.rs`
**Line 34** (in struct docstring):

```rust
/// A Fuzzy Query matches all of the documents
/// containing a specific term that is within
/// Levenshtein distance
///
/// **Note on Scoring:** All fuzzy matches receive the same score
/// regardless of edit distance (see Issue #563). For production use
/// cases where typos should rank lower than exact matches, consider
/// using the `bucket_sort` API with `TypoRule` instead.
///
/// # Example with TopDocs (traditional API)
/// ```rust
// ... existing example
```

**Impact**: Guides users to better API for their use case
**Lines changed**: +4 lines (docstring)
**Risk**: None (documentation only)

---

#### 5. `src/collector/mod.rs` (MODIFY - Optional)

**What to change:**
Add documentation explaining when to use collectors vs bucket sort.

**Location**: `src/collector/mod.rs`
**Line 80** (before trait implementation examples):

```rust
//! # Collectors vs Bucket Sort
//!
//! Tantivy provides two search paradigms:
//!
//! 1. **Collector-based search** (this module): Traditional approach where
//!    documents are scored with a single combined score and collected.
//!    Best for simple ranking or when you need custom collection logic.
//!
//! 2. **Bucket sort search** (`crate::search::bucket_sort`): Lexicographic
//!    ranking where documents are partitioned into strict priority buckets.
//!    Best for e-commerce, product search, or when exact matches should
//!    always rank higher than fuzzy matches regardless of BM25 score.
//!
//! See `crate::search` module for bucket sort API.
//!
//! # Implementing your own collectors.
```

**Impact**: Helps users choose the right approach
**Lines changed**: +15 lines (documentation)
**Risk**: None (documentation only)

---

#### 6. `Cargo.toml` (MODIFY - Optional)

**What to change:**
Add optional feature flag for bucket sort.

**Location**: `Cargo.toml`
**In `[dependencies]` or `[features]` section**:

```toml
[features]
default = ["mmap", "lz4", "quickwit"]
bucket_sort = []  # Enable experimental bucket sort API

[dependencies]
# ... existing dependencies
```

**Why**: Allows users to opt-in to bucket sort if desired, keeps it marked as experimental initially.

**Impact**: Makes feature discoverable, allows gradual rollout
**Lines changed**: +1 line
**Risk**: None (opt-in feature)

---

### EXISTING FILES TO LEAVE ALONE

These files do **NOT** need changes:

- ✅ `src/query/bm25.rs` - BM25 scoring still works, just used differently
- ✅ `src/query/boolean_query/` - Boolean queries unchanged
- ✅ `src/query/term_query/` - Term queries unchanged
- ✅ `src/collector/top_score_collector.rs` - Traditional collection still works
- ✅ `src/collector/count_collector.rs` - Count collector unchanged
- ✅ `src/collector/facet_collector.rs` - Facets unchanged
- ✅ `src/index/` - Indexing unchanged
- ✅ `src/indexer/` - Index writing unchanged
- ✅ `src/schema/` - Schema unchanged
- ✅ `src/tokenizer/` - Tokenization unchanged
- ✅ `src/store/` - Document store unchanged

**Key Point:** Bucket sort is **additive**, not replacing existing functionality.

---

### SUMMARY TABLE

| Category | File | Type | Lines | Priority | Risk |
|----------|------|------|-------|----------|------|
| **New** | `src/search/mod.rs` | Create | 50 | High | Low |
| **New** | `src/search/score_details.rs` | Create | 150 | High | Low |
| **New** | `src/search/bucket_sort.rs` | Create | 400 | **Critical** | Medium |
| **New** | `src/search/ranking_rules/mod.rs` | Create | 100 | **Critical** | Medium |
| **New** | `src/search/ranking_rules/typo.rs` | Create | 200 | **Critical** | High |
| **New** | `src/search/ranking_rule_graph/mod.rs` | Create | 150 | High | Medium |
| **New** | `src/search/ranking_rule_graph/typo_graph.rs` | Create | 100 | **Critical** | High |
| **New** | `src/search/query_graph/mod.rs` | Create | 200 | High | Medium |
| **New** | (8 more supporting files) | Create | ~1,400 | Medium | Low |
| **Modify** | `src/lib.rs` | Add module | +10 | High | Low |
| **Modify** | `src/core/searcher.rs` | Add method | +30 | Medium | Low |
| **Modify** | `src/query/automaton_weight.rs` | Add comment | +4 | Low | None |
| **Modify** | `src/query/fuzzy_query.rs` | Add docs | +4 | Low | None |
| **Modify** | `src/collector/mod.rs` | Add docs | +15 | Low | None |
| **Modify** | `Cargo.toml` | Add feature | +1 | Low | None |

**Total New Lines:** ~3,000 lines
**Total Modified Lines:** ~64 lines
**Total New Files:** 16 files
**Total Modified Files:** 6 files

---

### DEPENDENCY GRAPH

```
src/lib.rs
  └─ exports → src/search/mod.rs
                 ├─ bucket_sort.rs
                 │    └─ ranking_rules/mod.rs
                 │         ├─ typo.rs ⭐ CRITICAL
                 │         │    └─ ranking_rule_graph/typo_graph.rs ⭐
                 │         ├─ words.rs
                 │         ├─ proximity.rs
                 │         ├─ attribute.rs
                 │         └─ exactness.rs
                 ├─ score_details.rs
                 ├─ query_graph/mod.rs
                 └─ ranking_rule_graph/
                      ├─ mod.rs
                      ├─ typo_graph.rs ⭐
                      ├─ path_visitor.rs
                      └─ dead_ends_cache.rs

src/core/searcher.rs
  └─ uses → src/search::bucket_sort

src/query/fuzzy_query.rs
  └─ unchanged (just documentation)

src/query/automaton_weight.rs
  └─ unchanged (just comment)
```

**Critical Path** (minimum viable implementation):
1. `score_details.rs`
2. `ranking_rules/mod.rs` (trait)
3. `ranking_rule_graph/mod.rs` (trait)
4. `ranking_rule_graph/typo_graph.rs` ⭐
5. `ranking_rules/typo.rs` ⭐
6. `bucket_sort.rs`
7. `search/mod.rs`
8. `lib.rs` (export)

Everything else can be added incrementally!

---

### TESTING STRATEGY BY FILE

#### Unit Tests

**For each new ranking rule:**
```rust
// Example: src/search/ranking_rules/typo.rs
#[cfg(test)]
mod tests {
    #[test]
    fn test_typo_rule_buckets_ordered() {
        // Verify 0-typo bucket comes before 1-typo bucket
    }

    #[test]
    fn test_typo_rule_no_documents() {
        // Verify graceful handling when no matches
    }
}
```

#### Integration Tests

**In `tests/` directory:**
```rust
// tests/bucket_sort_integration.rs
#[test]
fn test_bucket_sort_vs_traditional_search() {
    // Compare results from bucket_sort vs TopDocs collector
    // Verify exact matches rank higher in bucket sort
}
```

#### Regression Tests

**Ensure backward compatibility:**
```rust
#[test]
fn test_existing_api_unchanged() {
    // Verify TopDocs collector still works exactly as before
}
```

---

## API Design

### Public API (High Level)

```rust
// For end users
use tantivy::search::{BucketSort, RankingRule};

let searcher = reader.searcher();

// Option 1: Use default ranking rules
let results = searcher.bucket_search(
    &query,
    10, // limit
)?;

// Option 2: Custom ranking rules
let mut bucket_sort = BucketSort::new()
    .with_typo_tolerance(2)
    .with_proximity()
    .with_custom_rule(MyCustomRule::new());

let results = bucket_sort.search(&searcher, &query, 10)?;

// Option 3: Full control
let ranking_rules: Vec<BoxRankingRule<_>> = vec![
    Box::new(WordsRule::new()),
    Box::new(TypoRule::new(2)), // max 2 typos
    Box::new(ProximityRule::new()),
    Box::new(AttributeRule::new()),
];

let results = bucket_sort::search(
    &searcher,
    query,
    ranking_rules,
    &universe,
    0,    // offset
    10,   // limit
)?;
```

### Results with Score Details

```rust
pub struct SearchResult {
    pub doc_address: DocAddress,
    pub score_details: Vec<ScoreDetails>,
}

impl SearchResult {
    /// Get global score (for thresholding)
    pub fn global_score(&self) -> f64 {
        ScoreDetails::global_score(self.score_details.iter())
    }

    /// Get explanation of why this doc ranked here
    pub fn explain(&self) -> String {
        format!(
            "Matched {} words with {} typos, proximity {}, in field {}",
            // ... parse score_details
        )
    }
}
```

---

## Migration Path

### Phase 1: Proof of Concept (2-3 weeks)

**Goal:** Implement typo bucket sort only

```rust
// Minimal implementation
pub struct SimpleTypoSort;

impl SimpleTypoSort {
    pub fn search(
        searcher: &Searcher,
        query: &str,
        field: Field,
        limit: usize,
    ) -> Result<Vec<DocAddress>> {
        let term = Term::from_field_text(field, query);

        // Bucket 0: Exact matches
        let exact_query = TermQuery::new(term.clone(), IndexRecordOption::Basic);
        let exact_docs = searcher.search(&exact_query, &DocSetCollector)?;

        // Bucket 1: 1-typo fuzzy matches
        let fuzzy1_query = FuzzyTermQuery::new(term.clone(), 1, true);
        let fuzzy1_docs = searcher.search(&fuzzy1_query, &DocSetCollector)?;
        let fuzzy1_docs = &fuzzy1_docs - &exact_docs; // Remove exact matches

        // Bucket 2: 2-typo fuzzy matches
        let fuzzy2_query = FuzzyTermQuery::new(term, 2, true);
        let fuzzy2_docs = searcher.search(&fuzzy2_query, &DocSetCollector)?;
        let fuzzy2_docs = &fuzzy2_docs - &exact_docs - &fuzzy1_docs;

        // Combine in order
        let mut results = vec![];
        results.extend(exact_docs.iter().take(limit));
        if results.len() < limit {
            results.extend(fuzzy1_docs.iter().take(limit - results.len()));
        }
        if results.len() < limit {
            results.extend(fuzzy2_docs.iter().take(limit - results.len()));
        }

        Ok(results)
    }
}
```

**Validation:** Test on product search, compare to current behavior.

### Phase 2: Core Infrastructure (4-6 weeks)

- Implement `RankingRule` trait
- Implement `QueryGraph` builder
- Implement `bucket_sort()` orchestrator
- Implement `TypoRule` properly with graph

### Phase 3: Additional Rules (3-4 weeks each)

- `WordsRule`
- `ProximityRule`
- `AttributeRule`
- `ExactnessRule`

### Phase 4: Optimizations (2-3 weeks)

- Dead ends cache
- Condition caching
- Cost-based pruning
- Performance benchmarking

### Phase 5: Polish & Documentation (2 weeks)

- Public API design
- Documentation
- Examples
- Migration guide

**Total Estimated Time:** 4-6 months for full implementation

---

## Testing Strategy

### Unit Tests

```rust
#[cfg(test)]
mod tests {
    #[test]
    fn test_typo_buckets_ordered() {
        let mut schema_builder = Schema::builder();
        let field = schema_builder.add_text_field("text", TEXT);
        let schema = schema_builder.build();
        let index = Index::create_in_ram(schema);

        let mut writer = index.writer_with_num_threads(1, 50_000_000)?;
        writer.add_document(doc!(field => "bluetooth"));
        writer.add_document(doc!(field => "blutooth"));
        writer.add_document(doc!(field => "bluetooh"));
        writer.commit()?;

        let reader = index.reader()?;
        let searcher = reader.searcher();

        let ranking_rules = vec![
            Box::new(TypoRule::new(2)),
        ];

        let results = bucket_sort(
            &searcher,
            "bluetooth",
            ranking_rules,
            &RoaringBitmap::new(), // universe
            0, // offset
            10, // limit
        )?;

        // First result should be exact match
        let doc = searcher.doc(results.docids[0])?;
        assert_eq!(doc.get_first(field).unwrap().as_text(), Some("bluetooth"));

        // Scores should show 0 typos for first result
        assert_eq!(results.scores[0][0], ScoreDetails::Typo(Typo {
            typo_count: 0,
            max_typo_count: 2,
        }));
    }
}
```

### Integration Tests

Test against real product search scenario:

```rust
#[test]
fn test_product_search_typo_ranking() {
    let index = create_product_index()?;

    // Add products
    add_product("Bluetooth Headphones", 99.99);
    add_product("Blutooth Speaker", 49.99); // 1 typo
    add_product("Wireless Headset", 79.99); // No match

    let results = search_products("bluetooth", 10)?;

    // Exact match should come first, even though speaker has lower price
    assert_eq!(results[0].name, "Bluetooth Headphones");
    assert_eq!(results[1].name, "Blutooth Speaker");
}
```

### Benchmark Comparisons

```rust
#[bench]
fn bench_current_tantivy(b: &mut Bencher) {
    // Current approach with no typo penalty
}

#[bench]
fn bench_bucket_sort(b: &mut Bencher) {
    // New bucket sort approach
}

// Target: <2x slowdown vs current, with much better relevance
```

---

## Open Questions

### 1. Should this be opt-in or replace default search?

**Option A:** New API, existing API unchanged
```rust
searcher.search(&query, &collector)           // Old way (unchanged)
searcher.bucket_search(&query, rules, limit)  // New way (opt-in)
```

**Option B:** Replace default behavior (breaking change)
```rust
// All searches use bucket sort by default
searcher.search(&query, &collector) // Now uses bucket sort internally
```

**Recommendation:** Option A for Tantivy. Let users opt-in.

### 2. How to handle BM25 scoring?

In MeiliSearch, BM25 is not used for lexicographic ranking. It can be:
- Ignored entirely (just use bucket order)
- Used as final tiebreaker within a bucket
- Exposed as optional `SortRule`

**Recommendation:** Use BM25 as tiebreaker within buckets.

### 3. Should the graph-based approach be exposed?

The ranking rule graph is complex. Options:
- Hide completely (implementation detail)
- Expose for advanced users
- Expose simplified version

**Recommendation:** Hide initially, expose later if needed.

### 4. Backward compatibility?

**Recommendation:**
- Add alongside existing API (no breaking changes)
- Deprecate `TopDocs` collector eventually
- Provide migration guide

---

## References

### MeiliSearch Code

- `meilisearch/crates/milli/src/search/new/bucket_sort.rs` - Main algorithm
- `meilisearch/crates/milli/src/search/new/ranking_rules.rs` - Trait definition
- `meilisearch/crates/milli/src/search/new/ranking_rule_graph/typo/mod.rs` - Typo implementation
- `meilisearch/crates/milli/src/search/new/ranking_rule_graph/cheapest_paths.rs` - Graph traversal

### Tantivy Code

- `tantivy/src/query/fuzzy_query.rs` - Current fuzzy implementation
- `tantivy/src/query/automaton_weight.rs` - Issue #563 location
- `tantivy/src/query/boolean_query/` - Boolean query combining
- `tantivy/src/collector/top_docs.rs` - Current top-k collection

### External Resources

- [Algolia Ranking Documentation](https://www.algolia.com/doc/guides/managing-results/relevance-overview/)
- [MeiliSearch Ranking Rules](https://www.meilisearch.com/docs/learn/core_concepts/relevancy)
- [Tantivy Issue #563](https://github.com/quickwit-oss/tantivy/issues/563)

---

## Conclusion

Implementing bucket sort in Tantivy is a **significant architectural change** but provides:

1. ✅ **Fixes Issue #563** - Typo penalty in ranking
2. ✅ **Better UX** - Exact matches always beat typos
3. ✅ **Composable** - Easy to add new ranking criteria
4. ✅ **Performance** - Lazy evaluation only generates needed buckets
5. ✅ **Competitive** - Brings Tantivy to parity with MeiliSearch/Typesense

The implementation is non-trivial but well-specified by MeiliSearch's open-source code. A phased approach allows for incremental progress and validation.

**Next Step:** Implement Phase 1 proof-of-concept to validate the approach on the product search example.
