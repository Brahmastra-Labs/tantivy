# Tantivy Codebase Analysis: Fuzzy Queries and Ranking System

**Generated:** 2025-11-02

---

## Executive Summary

This document provides a comprehensive analysis of how Tantivy's fuzzy query system works, where the typo penalty issue exists, and how the current ranking/scoring mechanisms function. The analysis covers:

1. Fuzzy query implementation (FuzzyTermQuery)
2. The AutomatonWeight and ConstScorer issue
3. Current ranking/scoring mechanisms
4. How collectors work (TopDocs)
5. Query module architecture

---

## 1. FUZZY QUERY IMPLEMENTATION (FuzzyTermQuery)

### Location
`src/query/fuzzy_query.rs` (347 lines)

### What It Does
FuzzyTermQuery matches all documents containing a term that is within a specified Levenshtein distance (0-2 edits).

### Key Components

#### 1.1 FuzzyTermQuery Struct
```rust
pub struct FuzzyTermQuery {
    /// What term are we searching
    term: Term,
    /// How many changes are we going to allow
    distance: u8,
    /// Should a transposition cost 1 or 2?
    transposition_cost_one: bool,
    /// is a starts with query
    prefix: bool,
}
```

**Public API Methods:**
- `new(term, distance, transposition_cost_one)` - Standard fuzzy match
- `new_prefix(term, distance, transposition_cost_one)` - Prefix fuzzy match (for last word)

#### 1.2 DFA-based Matching (DfaWrapper)
Uses Levenshtein automata to efficiently match terms:

```rust
pub(crate) struct DfaWrapper(pub DFA);

impl Automaton for DfaWrapper {
    fn start(&self) -> Self::State { ... }
    fn is_match(&self, state: &Self::State) -> bool { ... }
    fn can_match(&self, state: &u32) -> bool { ... }
    fn accept(&self, state: &Self::State, byte: u8) -> Self::State { ... }
}
```

**How it works:**
1. Takes a DFA (Deterministic Finite Automaton) from `levenshtein_automata` crate
2. Wraps it to implement `tantivy_fst::Automaton` trait
3. The DFA is built once per distance/transposition_cost_one combination using `OnceCell` for caching
4. Automaton traversal is O(term_length)

#### 1.3 Weight Creation Process
```rust
fn specialized_weight(&self) -> crate::Result<AutomatonWeight<DfaWrapper>> {
    // Static cache of automaton builders (2 transposition options × 3 distance levels)
    static AUTOMATON_BUILDER: [[OnceCell<LevenshteinAutomatonBuilder>; 2]; 3] = ...
    
    // Get or create builder for this distance/transposition combo
    let automaton_builder = AUTOMATON_BUILDER
        .get(self.distance as usize)?
        .get(self.transposition_cost_one as usize)?
        .get_or_init(|| {
            LevenshteinAutomatonBuilder::new(self.distance, self.transposition_cost_one)
        });
    
    // Build DFA from the term (either prefix or normal)
    let automaton = if self.prefix {
        automaton_builder.build_prefix_dfa(term_text)
    } else {
        automaton_builder.build_dfa(term_text)
    };
    
    // Wrap in AutomatonWeight
    Ok(AutomatonWeight::new(self.term.field(), DfaWrapper(automaton)))
}
```

#### 1.4 Distance Constraints
- **Allowed distances:** 0, 1, 2 (hardcoded limit in AUTOMATON_BUILDER array)
- **Transposition cost:** Can be 1 (Damerau-Levenshtein) or 2 (standard Levenshtein)
- **Maximum query terms per field:** Unlimited (only constrained by performance)

### Example Usage
```rust
let mut schema_builder = Schema::builder();
let field = schema_builder.add_text_field("text", TEXT);
let schema = schema_builder.build();

// Build fuzzy query
let term = Term::from_field_text(field, "bluetooth");
let query = FuzzyTermQuery::new(term, 2, true);  // Max 2 typos, transposition costs 1

// Search
let searcher = index.reader()?.searcher();
let top_docs = searcher.search(&query, &TopDocs::with_limit(20))?;
```

---

## 2. THE AUTOMATON WEIGHT AND CONST SCORER ISSUE (Issue #563)

### Location
`src/query/automaton_weight.rs` (212 lines)

### The Problem: Constant Scoring

#### 2.1 AutomatonWeight Structure
```rust
pub struct AutomatonWeight<A> {
    field: Field,
    automaton: Arc<A>,
    json_path_bytes: Option<Box<[u8]>>,
}
```

#### 2.2 The Critical Issue: scorer() Method

**Lines 87-111 of automaton_weight.rs:**

```rust
fn scorer(&self, reader: &SegmentReader, boost: Score) -> crate::Result<Box<dyn Scorer>> {
    let max_doc = reader.max_doc();
    let mut doc_bitset = BitSet::with_max_value(max_doc);
    let inverted_index = reader.inverted_index(self.field)?;
    let term_dict = inverted_index.terms();
    let mut term_stream = self.automaton_stream(term_dict)?;
    
    // Iterate through ALL matching terms from the automaton
    while term_stream.advance() {
        let term_info = term_stream.value();
        let mut block_segment_postings = inverted_index
            .read_block_postings_from_terminfo(term_info, IndexRecordOption::Basic)?;
        loop {
            let docs = block_segment_postings.docs();
            if docs.is_empty() { break; }
            for &doc in docs {
                // Add ALL matched docs to bitset (no differentiation)
                doc_bitset.insert(doc);
            }
            block_segment_postings.advance();
        }
    }
    
    let doc_bitset = BitSetDocSet::from(doc_bitset);
    
    // 🔴 CRITICAL BUG HERE:
    // All documents get the same score, regardless of edit distance!
    let const_scorer = ConstScorer::new(doc_bitset, boost);
    Ok(Box::new(const_scorer))
}
```

#### 2.3 Why This Is Wrong

**Current Behavior:**
```
Query: "bluetooth" with distance=2
Matches:
- "bluetooth"    (exact)     → Score: 1.0  ❌ Same score!
- "blutooth"     (1 typo)    → Score: 1.0  ❌ Same score!
- "bluetooh"     (2 typos)   → Score: 1.0  ❌ Same score!
```

**Why it happens:**
1. The DFA/automaton only tells us IF a term matches (0-2 edit distance away)
2. It does NOT tell us HOW FAR the match is
3. So the scorer must return a constant for all matches
4. All documents matching at ANY distance get identical scores

**The Root Cause:**
- Levenshtein automaton is designed for **membership testing** (is it in the set?), not for **scoring** (how close is it?)
- The DFA accepts/rejects but doesn't track the path distance

### 2.4 ConstScorer Implementation

**Location:** `src/query/const_score_query.rs` (Lines 89-143)

```rust
pub struct ConstScorer<TDocSet: DocSet> {
    docset: TDocSet,
    score: Score,  // Always returns same value
}

impl<TDocSet: DocSet + 'static> Scorer for ConstScorer<TDocSet> {
    fn score(&mut self) -> Score {
        self.score  // ← Returns constant, ignoring which doc or its properties
    }
}
```

**The docset it wraps (BitSetDocSet):**
- Simple bitset-based doc enumeration
- No frequency or position information
- No way to differentiate documents

### 2.5 What Information Is Lost

When AutomatonWeight creates a ConstScorer:
- ❌ No information about actual edit distance
- ❌ No frequency data (how often does the term appear in doc?)
- ❌ No position data (where in the document is the term?)
- ❌ No BM25 statistics applied
- ❌ No way to distinguish between exact, 1-typo, and 2-typo matches

---

## 3. RANKING AND SCORING MECHANISMS

### 3.1 Query → Weight → Scorer Chain

**The Flow:**

```
1. User creates Query
   └─ FuzzyTermQuery::new("bluetooth", 2, true)

2. Searcher.search() calls Query.weight()
   └─ FuzzyTermQuery.weight() → Creates AutomatonWeight

3. For each segment, Weight.scorer() is called
   └─ AutomatonWeight.scorer() → Creates ConstScorer (ISSUE!)

4. Collector iterates through scorer, calls Scorer.score()
   └─ ConstScorer.score() → Always returns 1.0

5. TopDocs collector ranks documents by score
   └─ All fuzzy matches have same score → Order is unpredictable
```

### 3.2 The Weight Trait

**Location:** `src/query/weight.rs` (134 lines)

```rust
pub trait Weight: Send + Sync + 'static {
    /// Returns the scorer for the given segment
    fn scorer(&self, reader: &SegmentReader, boost: Score) -> crate::Result<Box<dyn Scorer>>;

    /// Returns an explanation for the given document
    fn explain(&self, reader: &SegmentReader, doc: DocId) -> crate::Result<Explanation>;

    /// Returns the number documents within the given segment
    fn count(&self, reader: &SegmentReader) -> crate::Result<u32> { ... }

    /// Iterates through all documents and pushes to callback
    fn for_each(
        &self,
        reader: &SegmentReader,
        callback: &mut dyn FnMut(DocId, Score),
    ) -> crate::Result<()> { ... }

    /// Iterates through documents exceeding a threshold (used by TopDocs for pruning)
    fn for_each_pruning(
        &self,
        threshold: Score,
        reader: &SegmentReader,
        callback: &mut dyn FnMut(DocId, Score) -> Score,
    ) -> crate::Result<()> { ... }
}
```

**Key insight:** The Weight trait is **segment-specific** - each segment gets its own scorer instance.

### 3.3 The Scorer Trait

**Location:** `src/query/scorer.rs` (25 lines)

```rust
pub trait Scorer: downcast_rs::Downcast + DocSet + 'static {
    /// Returns the score for the current document
    ///
    /// This method will perform a bit of computation and is not cached
    fn score(&mut self) -> Score;
}

// Scorers are also DocSets, so they support:
// - advance() - move to next matching doc
// - seek(target) - jump to specific doc
// - doc() - get current doc ID
// - etc.
```

**Critical:** Scorers must be able to:
1. Iterate through matching documents (via DocSet interface)
2. Score each document independently
3. Support document pruning for optimization

### 3.4 Scoring Mechanisms in Other Query Types

**For comparison, how other query types handle scoring:**

#### Term Query
**Location:** `src/query/term_query/term_scorer.rs`

Uses BM25 scoring (from `src/query/bm25.rs`):
```rust
pub struct TermScorer {
    // BM25 statistics
    idf: f32,
    // Frequency reading
    freq_reading_option: FreqReadingOption,
    // Other fields...
}

impl Scorer for TermScorer {
    fn score(&mut self) -> Score {
        // Actual BM25 computation based on:
        // - Inverse document frequency (IDF)
        // - Term frequency (TF) in this document
        // - Field normalization
    }
}
```

#### Boolean Query
**Location:** `src/query/boolean_query/boolean_weight.rs`

Combines multiple scorers:
```rust
fn scorer(&self, reader: &SegmentReader, boost: Score) -> Box<dyn Scorer> {
    // For union: BufferedUnionScorer with score combiner
    // For intersection: intersect_scorers() utility
    // For optional: RequiredOptionalScorer
    // Uses ScoreCombiner trait to merge scores
}
```

#### ConstScoreQuery
**Location:** `src/query/const_score_query.rs`

Wraps another scorer but replaces its score:
```rust
impl Scorer for ConstScorer<TDocSet> {
    fn score(&mut self) -> Score {
        self.score  // Override any underlying score
    }
}
```

### 3.5 Key Difference: Why FuzzyTermQuery Can't Use BM25

The problem is architectural:

1. **TermQuery** can use BM25 because:
   - It knows exactly which terms match (no ambiguity)
   - It can look up frequency statistics for each term
   - It can apply IDF for the exact matched term

2. **FuzzyTermQuery** cannot easily use BM25 because:
   - The automaton matches many terms at different distances
   - Which term's statistics should we use?
   - Should "blutooth" be scored like "bluetooth" (high IDF) or like an actual "blutooth" entry (low IDF)?
   - Multiple possible interpretations exist

---

## 4. HOW COLLECTORS WORK (TopDocs Example)

### 4.1 TopDocs Collector

**Location:** `src/collector/top_score_collector.rs` (1997 lines)

TopDocs is a sophisticated collector that maintains a heap of top-K documents.

#### 4.2 Architecture

```
┌─────────────────────────────────────────────────┐
│            TopDocs Collector                     │
│  - Config: limit, offset, custom_sort            │
└────────────────┬────────────────────────────────┘
                 │
                 ├─ for_segment() → TopScoreSegmentCollector
                 │
                 └─ merge_fruits() → Combines results from all segments
                    using TopNComputer heap algorithm


┌─────────────────────────────────────────────────┐
│     TopScoreSegmentCollector (per-segment)       │
│  - Maintains MinHeap of top-K docs by score      │
│  - collect(doc, score) → Update heap             │
│  - harvest() → Return sorted results             │
└─────────────────────────────────────────────────┘


┌─────────────────────────────────────────────────┐
│       TopNComputer<Score, DocId>                 │
│  - Heap-based top-N algorithm                    │
│  - Capacity: 2*limit for efficiency              │
│  - Truncates at median when full                 │
│  - O(N + K) complexity for N docs, K results     │
└─────────────────────────────────────────────────┘
```

#### 4.3 Key Data Structures

**ComparableDoc:**
```rust
pub struct ComparableDoc<T, D, const REVERSE_ORDER: bool = false> {
    pub feature: T,              // Usually Score
    pub doc: D,                  // Usually DocId or DocAddress
}

// Implements Ord for sorting by feature, then by doc for stability
impl<T: PartialOrd, D: PartialOrd> Ord for ComparableDoc<T, D, R> {
    fn cmp(&self, other: &Self) -> Ordering {
        // 1. Compare by feature (score)
        let by_feature = self.feature.partial_cmp(&other.feature)
            .map(|ord| if R { ord.reverse() } else { ord })
            .unwrap_or(Ordering::Equal);
        
        // 2. If tied, compare by doc for stable sorting
        let lazy_by_doc = || self.doc.partial_cmp(&other.doc).unwrap_or(Ordering::Equal);
        by_feature.then_with(lazy_by_doc)
    }
}
```

**TopNComputer:**
```rust
pub struct TopNComputer<Score, D, const REVERSE_ORDER: bool = true> {
    buffer: Vec<ComparableDoc<Score, D, REVERSE_ORDER>>,
    top_n: usize,
    pub(crate) threshold: Option<Score>,  // Minimum score to keep
}
```

### 4.4 Collection Flow

**For simple TopDocs.with_limit(20):**

```
For each segment:
  1. Create TopSegmentCollector with limit=20
  2. Weight.for_each_pruning(threshold, reader, callback)
     └─ For each matching (doc, score):
        └─ TopSegmentCollector.collect(doc, score)
           └─ TopNComputer.push(score, doc)
              └─ If buffer.len() == 2*20:
                 └─ truncate_top_n() via select_nth_unstable()
                    └─ Updates threshold

After all segments:
  3. merge_fruits() → Combines all segment results
     └─ Creates new TopNComputer for limit+offset
     └─ Merges all segment results
     └─ Returns sorted final results

Result: Vec<(Score, DocAddress)>
```

### 4.5 Pruning Optimization

**Key feature for performance:**

```rust
// From TopNComputer.push()
pub fn push(&mut self, feature: Score, doc: D) {
    // Check threshold BEFORE adding
    if let Some(last_median) = self.threshold.clone() {
        if !REVERSE_ORDER && feature > last_median {
            return;  // Skip this doc, it won't make top-K
        }
        if REVERSE_ORDER && feature < last_median {
            return;  // Skip this doc
        }
    }
    
    // Only add if it might be in top-K
    // This saves memory and sorting time
}
```

**How Weight.for_each_pruning uses this:**

```rust
// From weight.rs
fn for_each_pruning(
    &self,
    mut threshold: Score,
    reader: &SegmentReader,
    callback: &mut dyn FnMut(DocId, Score) -> Score,
) -> Result<()> {
    let mut doc = scorer.doc();
    while doc != TERMINATED {
        let score = scorer.score();
        if score > threshold {
            // Only collect high-scoring docs
            threshold = callback(doc, score);  // Returns new threshold
        }
        doc = scorer.advance();
    }
    Ok(())
}
```

### 4.6 Why TopDocs Fails for Fuzzy Queries

**The problem with constant scoring:**

```
Searching "bluetooth" with FuzzyTermQuery(distance=2):

Matched documents:
  - Doc 0: "bluetooth"   (exact)
  - Doc 1: "blutooth"    (1 typo)
  - Doc 2: "bluetooh"    (2 typos)

All get score: 1.0

When TopDocs collects with threshold:
  Doc 0: score=1.0 > threshold → KEEP
  Doc 1: score=1.0 > threshold → KEEP (can't distinguish from Doc 0!)
  Doc 2: score=1.0 > threshold → KEEP (can't distinguish!)

Result: Order depends on:
  1. Segment order
  2. Internal doc ID order
  3. When heap truncation happens

❌ NO TYPO PENALTY APPLIED
```

### 4.7 Other Collector Types

For comparison:

**Count Collector:**
- Simply counts matching documents
- Doesn't score

**Custom Score Collector:**
- Allows custom scoring function from fast fields
- Can rank by price, popularity, etc.

**Facet Collector:**
- Counts documents per facet value
- No scoring

---

## 5. QUERY MODULE STRUCTURE

### 5.1 Module Organization

**Location:** `src/query/mod.rs` (118 lines)

```
src/query/
├── mod.rs                          # Module exports
├── query.rs                        # Query trait
├── weight.rs                       # Weight trait
├── scorer.rs                       # Scorer trait
│
├── fuzzy_query.rs                  # FuzzyTermQuery ⭐
├── automaton_weight.rs             # AutomatonWeight ⭐
├── regex_query.rs                  # Regex queries
│
├── term_query/
│   ├── mod.rs
│   ├── term_query.rs
│   ├── term_weight.rs
│   └── term_scorer.rs              # BM25 scoring
│
├── boolean_query/
│   ├── mod.rs
│   ├── boolean_query.rs
│   ├── boolean_weight.rs           # Union/intersection logic
│   ├── block_wand.rs               # Optimization
│   └── ... (internal scorers)
│
├── phrase_query/
│   ├── phrase_query.rs
│   ├── phrase_weight.rs
│   └── phrase_scorer.rs
│
├── range_query/
│   ├── range_query.rs
│   └── fast_field_range_doc_set.rs
│
├── const_score_query.rs            # Constant score wrapper
├── boost_query.rs                  # Score multiplier
│
├── union/
│   ├── simple_union.rs
│   ├── buffered_union.rs           # Optimized union
│   └── bitset_union.rs
│
├── intersection.rs                 # Doc intersection
├── disjunction.rs                  # Union with combiner
├── reqopt_scorer.rs                # Required/optional combiner
│
├── bm25.rs                         # BM25 statistics
├── explanation.rs                  # Score explanation
├── query_parser/                   # Query string parsing
└── ...
```

### 5.2 The Query Trait

**Location:** `src/query/query.rs` (~150 lines)

```rust
pub trait Query: Clone + Send + Sync + Debug {
    /// Returns a Weight for this query
    /// 
    /// The Weight is segment-specific and used to create Scorers
    fn weight(&self, enable_scoring: EnableScoring<'_>) -> crate::Result<Box<dyn Weight>>;

    /// Iterate through all terms in this query
    fn query_terms<'a>(&'a self, visitor: &mut dyn FnMut(&'a Term, bool));
}
```

### 5.3 Implementation Summary

| Query Type | Weight | Scorer | Scoring |
|-----------|--------|--------|---------|
| FuzzyTermQuery | AutomatonWeight | ConstScorer | None (all 1.0) ❌ |
| TermQuery | TermWeight | TermScorer | BM25 |
| BooleanQuery | BooleanWeight | Union/Intersection | Combined |
| PhraseQuery | PhraseWeight | PhraseScorer | Slop penalty |
| RangeQuery | - | BitSet | None |
| ConstScoreQuery | ConstWeight | Wrapped | Constant |

---

## 6. THE BUCKET SORT SPECIFICATION

### 6.1 What is Bucket Sort?

From `BUCKET_SORT_SPECIFICATION.md`:

**Core Principle:** Documents in Bucket A (lower typos) **always rank higher** than documents in Bucket B (more typos), regardless of any other factors.

```
Query: "bluetooth"

Bucket 0 (0 typos):    ["Bluetooth Headphones"]
Bucket 1 (1 typo):     ["Blutooth Speaker", "Bluetooh Monitor"]  
Bucket 2 (2 typos):    ["Bluetoo Device", "Bluethoth Gadget"]

✅ All exact matches return first
❌ Then all 1-typo matches
❌ Then all 2-typo matches
```

### 6.2 Why This Fixes Issue #563

**Current Problem:**
```rust
// All three have score 1.0
ConstScorer → score: 1.0  (exact)
ConstScorer → score: 1.0  (1 typo)
ConstScorer → score: 1.0  (2 typos)
```

**With Bucket Sort:**
```rust
// Explicit bucket ordering
Bucket 0: exact matches    (returned first)
Bucket 1: 1-typo matches   (returned only after bucket 0 exhausted)
Bucket 2: 2-typo matches   (returned last)
```

### 6.3 Implementation Plan

From the spec, 16 new files need to be created:

**Core files:**
1. `src/search/mod.rs` - Module root
2. `src/search/score_details.rs` - Metadata enums
3. `src/search/bucket_sort.rs` - Main orchestrator
4. `src/search/ranking_rules/mod.rs` - Trait definition
5. `src/search/ranking_rules/typo.rs` - Typo rule ⭐ **FIXES #563**
6. `src/search/ranking_rule_graph/mod.rs` - Graph structure
7. `src/search/ranking_rule_graph/typo_graph.rs` - Typo graph logic ⭐
8. `src/search/query_graph/mod.rs` - Query representation

Plus 8 more supporting files for other rules and optimizations.

### 6.4 Key Insight: The Typo Rule

From `ranking_rules/typo.rs` in the spec:

```rust
impl RankingRule<QueryGraph> for TypoRule {
    fn next_bucket(&mut self, searcher: &Searcher)
        -> crate::Result<Option<RankingRuleOutput<QueryGraph>>>
    {
        let graph = self.graph.as_ref().unwrap();

        // Iterate through costs: 0, 1, 2, ...
        while self.current_cost <= 2 {
            // Find all paths through graph with this EXACT cost
            let paths = graph.find_paths_with_cost(self.current_cost)?;
            
            if paths.is_empty() {
                self.current_cost += 1;
                continue;
            }

            // Collect documents matching this typo level
            let mut candidates = RoaringBitmap::new();
            for path in paths {
                let docids = resolve_path_docids(searcher, &path)?;
                candidates |= docids;
            }

            // Return bucket for this typo level
            let score = ScoreDetails::Typo(Typo {
                typo_count: self.current_cost as u8,
                max_typo_count: 2,
            });

            self.current_cost += 1;
            return Ok(Some(RankingRuleOutput { candidates, score, query }));
        }
        Ok(None)
    }
}
```

**This returns buckets separately for 0, 1, and 2 typos** instead of mixing them together!

---

## 7. SUMMARY: THE COMPLETE FLOW

### 7.1 Current Tantivy Flow (With Issue #563)

```
User Query: "bluetooth" with distance=2
    │
    ├─ FuzzyTermQuery::new(term, 2, true)
    │
    ├─ Query.weight() → AutomatonWeight
    │    └─ Builds DFA from "bluetooth"
    │    └─ DFA matches: "bluetooth", "blutooth", "bluetooh", etc.
    │
    ├─ For each segment:
    │    └─ Weight.scorer(segment, boost) → ConstScorer
    │         ├─ Enumerate ALL matching docs
    │         └─ All get score: 1.0  ❌ PROBLEM!
    │
    ├─ TopDocs Collector
    │    └─ Collects all (doc, 1.0) pairs
    │    └─ Can't distinguish exact from typo matches
    │    └─ Order is unpredictable ❌
    │
    └─ Results: Random order of all fuzzy matches
```

### 7.2 The Fixed Flow (With Bucket Sort)

```
User Query: "bluetooth" with typo tolerance 2
    │
    ├─ TypoRule initialization
    │    └─ Builds RankingRuleGraph with edges for 0, 1, 2 typos
    │
    ├─ Bucket 0 (0 typos):
    │    ├─ Execute TermQuery for exact matches only
    │    ├─ Return all matching docs
    │    └─ Return these docs to user first
    │
    ├─ Bucket 1 (1 typo):
    │    ├─ Execute FuzzyTermQuery with distance=1
    │    ├─ Remove already-returned docs from bucket 0
    │    ├─ Return remaining docs
    │    └─ Return these docs to user next
    │
    ├─ Bucket 2 (2 typos):
    │    ├─ Execute FuzzyTermQuery with distance=2
    │    ├─ Remove already-returned docs from buckets 0, 1
    │    ├─ Return remaining docs
    │    └─ Return these docs to user last
    │
    └─ Results: Properly ordered by typo penalty ✅
```

### 7.3 Key Differences

| Aspect | Current Tantivy | Bucket Sort |
|--------|-----------------|-------------|
| **Match type ranking** | No distinction | Strict hierarchy (0 < 1 < 2 typos) |
| **Scoring** | Single ConstScorer | Multiple buckets, explicit order |
| **Result order** | Unpredictable | Deterministic by typo count |
| **Performance** | Simple, fast | Lazy evaluation (generate buckets on demand) |
| **Use case** | Simple searches | E-commerce, product search, precise ranking |

---

## 8. CRITICAL CODE LOCATIONS

### Issue #563 Root Cause
- **File:** `src/query/automaton_weight.rs`
- **Lines:** 87-111 (scorer method)
- **Issue:** Returns `ConstScorer::new(doc_bitset, boost)` for ALL matches

### Why It Happens
- **File:** `src/query/fuzzy_query.rs`
- **Lines:** 134-174 (specialized_weight method)
- **Reason:** DFA only tests membership, not distance

### Related Files
- `src/query/bm25.rs` - Shows how other queries score
- `src/query/term_query/term_scorer.rs` - Correct scoring approach
- `src/collector/top_score_collector.rs` - Shows why constant scores fail in ranking

---

## 9. RECOMMENDATIONS

1. **Short-term (Issue #563 workaround):**
   - Document the limitation
   - Point users to custom query combinations
   - Suggest: `BooleanQuery(MUST exact) OR MUST fuzzy(distance=1) OR MUST fuzzy(distance=2)`

2. **Medium-term (Proper fix):**
   - Implement bucket sort as specified
   - Focus on TypoRule first (most critical)
   - Estimated effort: 4-6 months

3. **Long-term:**
   - Add more ranking rules (Words, Proximity, Attribute)
   - Optimize with dead-ends cache
   - Consider exposing RankingRuleGraph to advanced users

---

## 10. REFERENCES

- **Tantivy repo:** `src/query/` (fuzzy, automaton, weight, scorer)
- **Tantivy repo:** `src/collector/` (TopDocs collector)
- **MeiliSearch:** `bucket_sort`, `ranking_rules` implementations (reference)
- **Issue:** GitHub #563 - Fuzzy query typo penalty
- **Spec:** `BUCKET_SORT_SPECIFICATION.md` (in repo)

