# Search Engine Technology Comparison & Notes

**Date:** 2025-01-02
**Project:** Product Search Implementation using Tantivy

---

## Table of Contents
1. [Technology Comparison Matrix](#technology-comparison-matrix)
2. [Architecture: Library vs Server](#architecture-library-vs-server)
3. [Current Implementation Analysis](#current-implementation-analysis)
4. [Boolean Query Issues (AND/OR)](#boolean-query-issues-andor)
5. [Search Configuration & Features](#search-configuration--features)
6. [Recommendations](#recommendations)

---

## Technology Comparison Matrix

### Overview Table

| Feature | Tantivy | Toshi | MeiliSearch | Typesense | Elasticsearch |
|---------|---------|-------|-------------|-----------|---------------|
| **Architecture** | Library | Server | Server | Server | Server |
| **Language** | Rust | Rust | Rust | C++ | Java |
| **License** | MIT | MIT | MIT | GPL-3 | Apache-2/Elastic |
| **Based On** | Lucene concepts | Tantivy | Custom | Custom | Lucene |
| **Deployment** | Embed in app | Standalone/Cluster | Standalone | Standalone/Cluster | Cluster |
| **Primary Use Case** | Build custom search | General search server | Instant search UIs | Typo-tolerant search | Enterprise search |
| | | | | | |
| **SEARCH ALGORITHMS** | | | | | |
| Scoring | BM25 | BM25 (Tantivy) | Custom bucket sort | Custom TF-IDF | BM25 (configurable) |
| Typo Tolerance | Fuzzy (Levenshtein-2) | Fuzzy (Tantivy) | Levenshtein automaton | 0-2 typos (config) | Fuzzy (Levenshtein-2) |
| Complex Queries | ✅ Full boolean | ✅ Full boolean | ❌ Limited | 🟡 Basic | ✅ Full DSL |
| Terabyte Scale | ✅ Yes | ✅ Yes (sharded) | ❌ GB-scale only | 🟡 Limited | ✅ Yes |
| | | | | | |
| **EASE OF USE** | | | | | |
| Setup Complexity | 🟢 Cargo dep | 🟡 Deploy server | 🟢 Single binary | 🟢 Single binary | 🔴 Complex cluster |
| API | Code (Rust) | REST API | REST API | REST API | REST API |
| Tuning Required | 🔴 Deep knowledge | 🟡 Some config | 🟢 Minimal | 🟢 Minimal | 🔴 Expert level |
| Learning Curve | 🔴 Steep | 🟡 Medium | 🟢 Easy | 🟢 Easy | 🔴 Steep |
| | | | | | |
| **FEATURES** | | | | | |
| Faceting | ✅ Hierarchical | ✅ (via Tantivy) | ✅ Basic | ✅ Dynamic | ✅ Advanced |
| Aggregations | ✅ Full ES-compat | ✅ (via Tantivy) | ❌ Limited | ❌ Limited | ✅ Full |
| Synonyms | ❌ Manual | ❌ Manual | ✅ Built-in | ✅ Built-in | ✅ Built-in |
| Stemming | ✅ 18 languages | ✅ (via Tantivy) | ✅ Multiple | ✅ Multiple | ✅ Multiple |
| Geospatial | ❌ No | ❌ No | 🟡 Basic | ✅ Full | ✅ Full |
| Vector Search | ❌ No | ❌ No | ❌ No | ✅ HNSW | ✅ kNN |
| | | | | | |
| **PERFORMANCE** | | | | | |
| Search Speed | ⚡⚡⚡⚡⚡ <1ms | ⚡⚡⚡⚡ <2ms | ⚡⚡⚡⚡⚡ <1ms | ⚡⚡⚡⚡ <5ms | ⚡⚡⚡ 5-20ms |
| Memory Usage | 🟢 Tiny (mmap) | 🟡 Moderate | 🟡 Moderate | 🟡 Moderate | 🔴 High (GB) |
| Indexing Speed | ⚡⚡⚡⚡⚡ Very fast | ⚡⚡⚡⚡ Fast | ⚡⚡⚡⚡ Fast | ⚡⚡⚡ Good | ⚡⚡ Moderate |
| Concurrent Users | ✅ Excellent | ✅ Good | ✅ Good | ✅ Good | ✅ Excellent |
| | | | | | |
| **DEPLOYMENT** | | | | | |
| Horizontal Scale | ❌ No (library) | ✅ Sharding | ❌ Single node | 🟡 Clustering (exp) | ✅ Full distributed |
| High Availability | ❌ App-dependent | ✅ Yes | ❌ Single node | 🟡 Limited | ✅ Full HA |
| Backup/Restore | App-dependent | File-based | File-based | File-based | Snapshot API |
| Monitoring | Custom | Basic metrics | Dashboard | Metrics API | Full observability |

---

## Architecture: Library vs Server

### The Lucene ↔ Elasticsearch Analogy

```
Lucene (Java)          →  Elasticsearch (Java)
   ↓ Rust equivalent      ↓ Rust equivalent
Tantivy (Rust)         →  Toshi (Rust)
```

### Tantivy (Library)
**What it is:** Like Lucene - a library you embed in your application

**Pros:**
- ✅ Maximum control and customization
- ✅ Zero network overhead
- ✅ Minimal memory footprint
- ✅ Embed directly in your app
- ✅ No external dependencies
- ✅ Fastest possible performance

**Cons:**
- ❌ No REST API (you build it)
- ❌ No sharding/clustering (single-machine)
- ❌ More code to write
- ❌ Steeper learning curve

**Use when:**
- Building custom search applications
- Performance is critical
- Single-machine scale is sufficient
- You want full control
- Rust expertise available

### Toshi (Server)
**What it is:** Like Elasticsearch - a search server built on Tantivy

**Pros:**
- ✅ REST API out of the box
- ✅ Sharding and replication
- ✅ Consul for service discovery
- ✅ All Tantivy features
- ✅ Familiar ES-like API

**Cons:**
- ❌ Less maintained (last update 2021)
- ❌ Smaller community
- ❌ Limited documentation
- ❌ Fewer features than ES

**Use when:**
- Want REST API + Tantivy performance
- Need basic clustering
- Don't want ES complexity
- Okay with less mature project

### MeiliSearch (Server)
**What it is:** Specialized instant search server, NOT based on Tantivy

**Philosophy:**
> "We focus on a subset of what you could build with Lucene/Elastic. Super fast and ultra relevant search for end-users." - MeiliSearch team

**Algorithms:**
- Inverted index (custom implementation)
- Levenshtein automaton for typos
- Bucket sort for ranking (not BM25)
- Optimized for search-as-you-type

**Pros:**
- ✅ Zero-config instant search
- ✅ Excellent typo tolerance
- ✅ Beautiful relevance out of box
- ✅ Fast indexing
- ✅ Easy API
- ✅ Great DX (developer experience)

**Cons:**
- ❌ Cannot handle terabyte-scale data
- ❌ Limited complex queries
- ❌ Not for analytical queries
- ❌ Single-node only

**Use when:**
- Customer-facing search UI
- <100GB data
- Typo tolerance is critical
- Want easy setup
- Don't need ES complexity

### Typesense (Server)
**What it is:** Similar to MeiliSearch, specialized for typo-tolerant search

**Algorithms:**
- Custom inverted index (C++)
- Typo tolerance (0-2 edits configurable)
- Custom ranking algorithm
- HNSW for vector search

**Pros:**
- ✅ Excellent typo tolerance
- ✅ Faceted search
- ✅ Geospatial search
- ✅ Vector/semantic search
- ✅ Fast performance
- ✅ Good documentation
- ✅ Active development

**Cons:**
- ❌ GPL-3 license (commercial license available)
- ❌ Not based on Lucene/Tantivy concepts
- ❌ Limited aggregations vs ES
- ❌ Clustering still experimental

**Use when:**
- E-commerce product search
- Need geo + facets + typos
- Want REST API
- Open-source alternative to Algolia
- Don't need terabyte scale

---

## Current Implementation Analysis

### What We Built

**File:** `/Users/tristen/Desktop/tantivity/tantivy/examples/product_search_web.rs`

**Stack:**
- Tantivy 0.25.0 (search library)
- Axum (web framework)
- Tokio (async runtime)
- 2,000,000 product dataset

**Architecture:**
```
Browser (JavaScript)
    ↓ HTTP GET /api/search?q=lamp&min_price=50
Axum Web Server
    ↓ Rust function call
Tantivy Search Engine
    ↓ Query execution
Results → JSON → Browser
```

### Search Configuration

#### Schema Definition
```rust
let mut schema_builder = Schema::builder();
let id = schema_builder.add_text_field("id", STRING | STORED);
let name = schema_builder.add_text_field("name", TEXT | STORED);
let description = schema_builder.add_text_field("description", TEXT | STORED);
let price = schema_builder.add_f64_field("price", INDEXED | STORED | FAST);
let category = schema_builder.add_text_field("category", STRING | STORED | FAST);
```

**Field Types:**
- `name` - TEXT (tokenized, full-text searchable)
- `description` - TEXT (tokenized, full-text searchable)
- `price` - F64 with FAST (range queries, sorting)
- `category` - STRING with FAST (exact match, faceting)
- `id` - STRING (exact match only)

**Index Options:**
- `TEXT` → Tokenized, term frequency, positions (for phrase queries)
- `STORED` → Original value retrievable
- `FAST` → Column-oriented storage (fast filtering/sorting)
- `INDEXED` → Inverted index for searching

#### Text Analysis
**Default tokenizer:** SimpleTokenizer + RemoveLongFilter(40) + LowerCaser

**What this means:**
- Splits on punctuation and whitespace
- Converts to lowercase
- Removes tokens >40 chars
- **NO stemming** (headphone ≠ headphones)
- **NO stop word removal** (the, a, an are indexed)
- **NO synonym expansion** (lamp ≠ light)

### Query Construction

**Current query logic in `perform_search()`:**

```rust
// For each query token:
for term_str in query_str.split_whitespace() {
    // Search in name field
    let name_query = FuzzyTermQuery::new(name_term, 2, true);

    // Search in description field
    let desc_query = FuzzyTermQuery::new(desc_term, 2, true);

    // Combine with OR
    let text_query = BooleanQuery::new(vec![
        (Occur::Should, name_query),
        (Occur::Should, desc_query),
    ]);

    // All tokens must match (AND)
    subqueries.push((Occur::Must, text_query));
}
```

**What this does:**
```
Query: "wooden lamp"

Expands to:
  (name:wooden OR description:wooden)    ← Must match
  AND
  (name:lamp OR description:lamp)        ← Must match
```

**Fuzzy matching:**
- Levenshtein distance = 2
- "lamp" matches: lamp, lmap, lamp1, lamps (maybe)
- "tabel" matches: table
- Transpositions enabled: "almp" → "lamp"

---

## Boolean Query Issues (AND/OR)

### The Problem

**User expectation:** "Show me products containing 'wooden' OR 'lamp'"
**Current behavior:** "Show me products containing 'wooden' AND 'lamp'"

### Why This Happens

Our current implementation uses `Occur::Must` for each token:

```rust
// ❌ Current implementation
for term_str in query_str.split_whitespace() {
    subqueries.push((Occur::Must, text_query));  // ← MUST = AND
}
```

This means ALL tokens must be present.

### The Fix Options

#### Option 1: Default to OR (More Results)
```rust
// ✅ More forgiving search
for term_str in query_str.split_whitespace() {
    subqueries.push((Occur::Should, text_query));  // ← SHOULD = OR
}
```

**Result:** "wooden lamp" finds items with wooden OR lamp
**Scoring:** Items with both rank higher

#### Option 2: Support Query Syntax (User Control)
```rust
// Allow user to specify: "wooden AND lamp" or "wooden OR lamp"
// Use QueryParser instead of manual construction
let query_parser = QueryParser::for_index(&index, vec![name_field, desc_field]);
let query = query_parser.parse_query("wooden AND lamp")?;
```

**Supported syntax:**
- `wooden AND lamp` - Both required
- `wooden OR lamp` - Either required
- `wooden lamp` - Default (configurable)
- `+wooden lamp` - wooden required, lamp optional
- `wooden -plastic` - wooden yes, plastic no
- `"wooden lamp"` - Exact phrase

#### Option 3: Hybrid Approach (Best for E-commerce)
```rust
// Use OR by default, but boost documents with all terms
let should_query = BooleanQuery::new(
    tokens.map(|t| (Occur::Should, fuzzy_query(t)))
);

// Optionally boost if all terms present
// This happens naturally with BM25 scoring
```

### Current Behavior Examples

**Query:** "modern lamp"

```
✅ Matches: "Modern Wooden Lamp" (both present)
✅ Matches: "Modern Floor Lamp" (both present)
❌ Misses: "Vintage Lamp" (no "modern")
❌ Misses: "Modern Desk" (no "lamp")
```

**Query:** "wooden"

```
✅ Matches: "Wooden Chair"
✅ Matches: "Oak Wooden Table"
✅ Matches: "Wooden Lamp"
(All have "wooden")
```

### Why AND Makes Sense for Some Cases

**Multi-term specific queries:**
- "bluetooth wireless headphones" → Want all 3 attributes
- "red leather sofa" → Want all 3 qualities
- "modern glass coffee table" → Specific item

**Why OR Makes Sense for E-commerce:**
- "lamp light" → Synonyms, show both
- "chair seat" → Similar items
- "desk table" → Related products
- More results = better user experience

### Recommendation for Product Search

Use **OR with minimum_should_match**:

```rust
// At least 60% of terms should match for multi-term queries
let min_should_match = (num_tokens as f32 * 0.6).ceil() as usize;

let boolean_query = BooleanQuery::builder()
    .add_clauses(subqueries)
    .set_min_should_match(min_should_match)
    .build();
```

**Examples:**
- 1 token: Must match (100%)
- 2 tokens: At least 1 must match (50%+)
- 3 tokens: At least 2 must match (67%)
- 4 tokens: At least 3 must match (75%)

---

## Search Configuration & Features

### What We Have

#### ✅ Implemented
1. **Fuzzy Search** - Levenshtein distance 2, typo tolerance
2. **Multi-field Search** - name + description
3. **Price Range Filtering** - min/max with range queries
4. **Category Filtering** - exact match on category field
5. **Field Storage** - Fast field access for price/category
6. **Live Search** - 150ms debounce in frontend
7. **Result Limiting** - Top 20 results
8. **Scoring** - BM25 (default, not configurable)

#### ❌ Not Implemented
1. **Synonyms** - "lamp" ≠ "light"
2. **Stemming** - "lamps" ≠ "lamp"
3. **Stop Words** - "the", "a", "an" are indexed (noise)
4. **Query Suggestions** - No "did you mean"
5. **Autocomplete** - No completion API
6. **Facet Counts** - Can't show "Furniture (1,234)"
7. **Popularity Ranking** - No sales/rating boost
8. **Highlighting** - No matched term highlights
9. **Analytics** - No query tracking
10. **OR Support** - Currently AND only

### Configuration Details

#### Fuzzy Query Configuration
```rust
FuzzyTermQuery::new(term, distance, prefix)
```
- `distance: 2` - Max Levenshtein edits
- `prefix: true` - Transpositions count as 1 edit
- **Cannot configure:** More than 2 distance

#### Range Query Configuration
```rust
RangeQuery::new(
    Bound::Included(Term::from_field_f64(price_field, min)),
    Bound::Included(Term::from_field_f64(price_field, max))
)
```
- Inclusive bounds by default
- Can use `Bound::Excluded` or `Bound::Unbounded`

#### Result Limiting
```rust
let top_docs = searcher.search(&query, &TopDocs::with_limit(20))?;
```
- **Fixed at 20** in current implementation
- Should be configurable per request

#### Search Timeout
- **None configured** - searches can block indefinitely
- **Should add:** Query timeout for safety

### Performance Characteristics

**2 Million Products:**
- Index size: ~1.5GB on disk
- Memory usage: ~200-400MB resident
- Indexing time: ~30-40 seconds
- Search latency: <5ms (exact), <10ms (fuzzy)

**Bottlenecks:**
1. **Fuzzy search** - Most expensive operation
2. **Multi-term queries** - Linear with number of tokens
3. **Description search** - Large text fields
4. **Result retrieval** - Document decompression

**Optimizations in place:**
- Fast fields for filtering (no doc decompression)
- Block WAND for boolean queries (skips low-scoring docs)
- SIMD compression (if SSE2 available)
- Mmap for zero-copy file access

---

## Recommendations

### Immediate Improvements

#### 1. Fix Boolean Logic (Critical)
```rust
// Change from AND to OR
for term_str in query_str.split_whitespace() {
    subqueries.push((Occur::Should, text_query));  // ← Change here
}
```

#### 2. Add Stemming
```rust
// Use English stemmer tokenizer
let en_stem = tantivy::tokenizer::TextAnalyzer::from(SimpleTokenizer)
    .filter(RemoveLongFilter::limit(40))
    .filter(LowerCaser)
    .filter(Stemmer::new(Language::English));

index.tokenizers()
    .register("en_stem", en_stem);

// Use in schema
schema_builder.add_text_field("name",
    TextOptions::default()
        .set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer("en_stem")
        )
        .set_stored()
);
```

#### 3. Add Synonym Expansion (Application Layer)
```rust
// Before searching, expand query
fn expand_synonyms(query: &str) -> String {
    let synonyms = HashMap::from([
        ("lamp", vec!["lamp", "light", "lighting"]),
        ("chair", vec!["chair", "seat", "seating"]),
        ("desk", vec!["desk", "table", "workstation"]),
    ]);

    // Expand and create OR query
    let mut expanded = Vec::new();
    for token in query.split_whitespace() {
        if let Some(syns) = synonyms.get(token) {
            let syn_group = syns.join(" OR ");
            expanded.push(format!("({})", syn_group));
        } else {
            expanded.push(token.to_string());
        }
    }
    expanded.join(" AND ")
}
```

#### 4. Add Result Highlighting
```rust
use tantivy::snippet::{SnippetGenerator, Snippet};

let snippet_generator = SnippetGenerator::create(
    &searcher,
    &query,
    name_field
)?;

let snippet: Snippet = snippet_generator.snippet_from_doc(&doc);
let highlighted = snippet.to_html();
// Returns: "Modern <b>Wooden</b> <b>Lamp</b>"
```

### Medium-term Enhancements

#### 5. Add Facet Counts
```rust
use tantivy::collector::FacetCollector;

let mut facet_collector = FacetCollector::for_field("category");
facet_collector.add_facet("/furniture");
facet_collector.add_facet("/lighting");

let facet_counts = searcher.search(&query, &facet_collector)?;
// Returns: { "furniture": 1234, "lighting": 567 }
```

#### 6. Add Popularity Ranking
```rust
// Add to schema
let sales_count = schema_builder.add_u64_field("sales_count", FAST);
let rating = schema_builder.add_f64_field("rating", FAST);

// Custom scoring
use tantivy::collector::CustomScoreTopCollector;

let score_fn = |segment_reader: &SegmentReader, doc_id: DocId, score: Score| {
    let sales = segment_reader.fast_fields().u64("sales_count")?.get(doc_id);
    let rating = segment_reader.fast_fields().f64("rating")?.get(doc_id);

    // Combine BM25 with business signals
    score * (1.0 + (sales as f64).log10() * 0.1) * (rating / 5.0)
};
```

#### 7. Add Query Suggestions
```rust
// Use prefix queries for autocomplete
fn get_suggestions(prefix: &str, index: &Index) -> Vec<String> {
    // Build prefix query
    let term = Term::from_field_text(name_field, prefix);
    // Use term dictionary to get completions
    // Return top 10 by frequency
}
```

### Long-term Considerations

#### 8. Consider Migration to Typesense
**If you need:**
- Out-of-box synonyms ✅
- Geo search ✅
- Vector search ✅
- Less maintenance ✅
- REST API focus ✅

**Cost:**
- Lose Tantivy's raw speed
- GPL-3 license
- Less customization

#### 9. Build Synonym Layer
If staying with Tantivy, build comprehensive synonym service:
```rust
struct SynonymExpander {
    synonyms: HashMap<String, Vec<String>>,
    word_net: WordNet,  // External dictionary
}
```

#### 10. Add Analytics Pipeline
```rust
struct QueryAnalytics {
    query_log: Vec<QueryEvent>,
    click_tracking: HashMap<(String, String), usize>,
}

// Feed back into ranking
fn get_popularity_boost(product_id: &str, query: &str) -> f64 {
    analytics.get_click_through_rate(query, product_id)
}
```

---

## Summary Recommendations

### For Your Product Search Use Case

**Best Choice:** Typesense 🌟
- All e-commerce features built-in
- Typos + synonyms + facets + geo
- REST API (easy Flutter integration)
- Active development
- Good performance

**Second Choice:** Tantivy + Custom Layer 🛠️
- Maximum performance
- Full control
- Learning experience
- More work required

**Third Choice:** MeiliSearch 🚀
- Easiest setup
- Great UX
- No geo/vector search
- Single-node only

**Not Recommended:** Toshi ⚠️
- Unmaintained
- Better to use Tantivy directly or go to Typesense

### Key Takeaways

1. **Tantivy is a library** - You build the server (we did with Axum)
2. **MeiliSearch/Typesense are servers** - They handle the HTTP layer
3. **OR vs AND matters** - Current implementation is too strict
4. **Synonyms are critical** - Not built into Tantivy
5. **Performance is excellent** - <5ms with 2M products
6. **Missing features** - Need to build or switch to full server

---

## Next Steps

1. **Fix boolean logic** - Change to OR with minimum_should_match
2. **Add stemming** - Use en_stem tokenizer
3. **Test with real queries** - See what users actually search
4. **Measure relevance** - Are top results actually good?
5. **Consider Typesense** - If too much work to build features

**Questions to answer:**
- Is <5ms fast enough? (Probably yes)
- Is 2M products enough scale? (Depends on growth)
- Do we need geo search? (Store locations?)
- How important are synonyms? (Very, for UX)
- Will we build custom ML ranking? (Effort?)

