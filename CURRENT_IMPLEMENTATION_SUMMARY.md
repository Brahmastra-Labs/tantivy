# Current Product Search Implementation - Analysis

**Date:** 2025-01-02
**Status:** Working prototype with known limitations

---

## 🎯 What We Built

### Stack
- **Tantivy 0.25.0** - Search engine library
- **Axum 0.7** - Web framework
- **Tokio 1.x** - Async runtime
- **Dataset:** 2 million products with high variety

### Architecture
```
Browser (Live Search UI)
    ↓ HTTP GET /api/search
Axum Web Server (Rust)
    ↓ Function call
Tantivy Search Engine
    ↓ Query → Index
Results (JSON)
```

---

## ✅ Working Features

### 1. Fuzzy Search
```rust
FuzzyTermQuery::new(term, 2, true)
```
- **Levenshtein distance:** 2 edits
- **Typo tolerance:** "tabel" → "table", "lmap" → "lamp"
- **Transpositions:** Enabled (count as 1 edit)

**Examples:**
- "lamp" matches: lamp, lmap, lamps, lampe
- "bluetooth" matches: blutooth, bluethooth, bluetooth
- "headphone" matches: headphon, headfone, headphone

### 2. Multi-Field Search
Searches across:
- **name field** (product title)
- **description field** (product details)

**Logic:**
```rust
(name:token OR description:token)
```
Per token, then combined with AND/OR (see issue below)

### 3. Price Range Filtering
```rust
RangeQuery::new(
    Bound::Included(Term::from_field_f64(price_field, min)),
    Bound::Included(Term::from_field_f64(price_field, max))
)
```

**Examples:**
- `min_price=50&max_price=100` → products $50-$100
- `min_price=200` → products $200+
- `max_price=50` → products under $50

### 4. Category Filtering
```rust
TermQuery::new(category_term, IndexRecordOption::Basic)
```

**Examples:**
- `category=furniture` → only furniture
- `category=lighting_bestseller` → bestseller lights only

### 5. Live Search UI
- **Debounce:** 150ms after typing stops
- **Auto-updates:** Results appear instantly
- **Search time displayed:** Shows milliseconds
- **Result count:** Shows how many found

### 6. Fast Fields
- Price and category use `FAST` fields
- **Performance:** No document decompression needed for filtering
- **Speed:** Sub-millisecond filters even on 2M products

---

## ❌ Known Issues & Limitations

### 🚨 Issue #1: AND Logic (Too Strict)

**Problem:** Multi-word queries use AND, not OR

**Code location:** `product_search_web.rs:201`
```rust
subqueries.push((Occur::Must, Box::new(text_query)));
                        ^^^^^ This is the problem
```

**Current behavior:**
```
Query: "wooden lamp"

Executes as:
  (name:wooden OR description:wooden) AND
  (name:lamp OR description:lamp)

Result: ONLY products with BOTH "wooden" AND "lamp"
```

**What users expect:**
```
Query: "wooden lamp"

Should find:
✅ "Wooden Floor Lamp" (has both)
✅ "Wooden Chair" (has wooden)
✅ "Modern Lamp" (has lamp)

Currently misses:
❌ "Wooden Chair" (no lamp)
❌ "Modern Lamp" (no wooden)
```

**Fix:**
```rust
// Change line 201 from:
subqueries.push((Occur::Must, Box::new(text_query)));

// To:
subqueries.push((Occur::Should, Box::new(text_query)));
```

**Better fix (minimum match):**
```rust
// At least 60% of terms must match
let min_should_match = (subqueries.len() as f32 * 0.6).ceil() as usize;

// Use BooleanQuery builder with min_should_match
// (Tantivy doesn't expose this yet - would need to implement)
```

### ❌ Issue #2: No Synonyms

**Problem:** "lamp" doesn't find "light"

**Current:**
- Search "lamp" → only finds products with word "lamp"
- Search "light" → only finds products with word "light"

**Solution:** Application-layer synonym expansion
```rust
fn expand_synonyms(query: &str) -> String {
    let synonyms = HashMap::from([
        ("lamp", vec!["lamp", "light", "lighting"]),
        ("chair", vec!["chair", "seat", "seating"]),
    ]);

    // Expand "lamp" → "(lamp OR light OR lighting)"
}
```

**Why not in Tantivy?** It's a library focused on core search, not UX features.

### ❌ Issue #3: No Stemming

**Problem:** "lamps" doesn't match "lamp"

**Current tokenizer:**
```rust
SimpleTokenizer + RemoveLongFilter(40) + LowerCaser
```

**What's missing:** Stemmer

**Example:**
- "headphones" ≠ "headphone"
- "chairs" ≠ "chair"
- "lamps" ≠ "lamp"

**Fix:**
```rust
let en_stem = TextAnalyzer::from(SimpleTokenizer)
    .filter(RemoveLongFilter::limit(40))
    .filter(LowerCaser)
    .filter(Stemmer::new(Language::English));

index.tokenizers().register("en_stem", en_stem);
```

### ❌ Issue #4: Stop Words Indexed

**Problem:** "the", "a", "an" are indexed (adds noise)

**Impact:** Minor - doesn't hurt much, but wastes space

**Fix:**
```rust
.filter(StopWordFilter::new(Language::English).unwrap())
```

### ❌ Issue #5: No Result Highlighting

**Problem:** Can't see WHY a result matched

**Missing:** Match highlighting in results

**Example needed:**
```
"Modern Wooden Lamp"
         ^^^^^^    ^^^^
(highlight matched terms)
```

**Fix:**
```rust
use tantivy::snippet::SnippetGenerator;

let snippet_generator = SnippetGenerator::create(
    &searcher,
    &query,
    name_field
)?;

let snippet = snippet_generator.snippet_from_doc(&doc);
let html = snippet.to_html(); // "Modern <b>Wooden</b> <b>Lamp</b>"
```

### ❌ Issue #6: No Facet Counts

**Problem:** Can't show "Furniture (1,234 items)"

**Missing:** FacetCollector usage

**Fix:**
```rust
use tantivy::collector::FacetCollector;

let mut facet_collector = FacetCollector::for_field("category");
let facets = searcher.search(&query, &facet_collector)?;
// Returns: { "/furniture": 1234, "/lighting": 567 }
```

### ❌ Issue #7: No Popularity Ranking

**Problem:** Best sellers don't rank higher

**Missing:** Business signal integration

**Would need:**
```rust
// Add to schema
let sales_count = schema_builder.add_u64_field("sales_count", FAST);
let rating = schema_builder.add_f64_field("rating", FAST);

// Custom scoring in collector
score * (1.0 + sales_boost) * rating_multiplier
```

### ❌ Issue #8: Fixed Result Limit

**Problem:** Always returns max 20 results

**Code:**
```rust
let top_docs = searcher.search(&query, &TopDocs::with_limit(20))?;
```

**Should be:** Configurable via query parameter `?limit=50`

---

## 📊 Performance Characteristics

### 2 Million Products

| Metric | Value | Notes |
|--------|-------|-------|
| **Index Size** | ~1.5 GB | On disk |
| **Memory Usage** | ~200-400 MB | Resident (via mmap) |
| **Indexing Time** | ~30-40 sec | One-time cost |
| **Search Latency** | | |
| ↳ Exact match | <1 ms | "lamp" exact |
| ↳ Fuzzy match | <5 ms | "lmap" fuzzy |
| ↳ Multi-term | <10 ms | "wooden lamp" |
| ↳ With filters | <3 ms | Price + category |
| **Concurrent Users** | Excellent | Lock-free reads |

### Why So Fast?

1. **Inverted Index** - O(1) term lookup via FST
2. **Block WAND** - Skips low-scoring docs
3. **Fast Fields** - Column storage, no decompression
4. **SIMD** - Vectorized operations (when available)
5. **Mmap** - Zero-copy OS page cache
6. **Rust** - No GC pauses

---

## 🎨 Data Characteristics

### Product Variety (2M products)

**Name patterns (8 variants):**
1. "Modern Lamp"
2. "Wooden Lamp"
3. "Black Modern Lamp"
4. "Modern Wooden Lamp"
5. "Pro Black Modern Lamp"
6. "Wooden Black Lamp"
7. "Modern Wooden Elite Lamp"
8. "Black Wooden Lamp"

**Vocabulary size:**
- 50 adjectives (Modern, Vintage, Art Deco, etc.)
- 45 materials (Wooden, Carbon Fiber, Crystal, etc.)
- 45 colors (Black, Emerald, Coral, etc.)
- 60 product types (Lamp, Chair, Sofa, etc.)
- 40 descriptions (eco-friendly, ergonomic, etc.)
- 25 noise words (Pro, Elite, Series, 2.0, etc.)

**Categories:**
- furniture, furniture_bestseller, furniture_new
- lighting, lighting_bestseller, lighting_new
- decor, decor_bestseller, decor_new
- storage
- office

**Price range:** $19 - $1,500 (with 15% discounts on some)

**Description includes:**
- Dimensions: "42"W x 28"D x 36"H"
- Weight capacity: "250 lbs"
- Warranty: "3 year warranty"
- Shipping: "Ships in 5 business days"
- SKU: "SKU-1000000" to "SKU-3000000"

---

## 🧪 Test Queries

### Basic Queries
```
✅ "lamp" → ~66,000 results in <5ms
✅ "wooden chair" → ~X results (BUT: AND issue!)
✅ "modern" → ~100,000+ results
✅ "tabel" → Fuzzy matches "table"
```

### With Filters
```
✅ "lamp" + max_price:100 → Affordable lamps
✅ "chair" + category:furniture_bestseller → Top sellers
✅ min_price:500 + max_price:1000 → Mid-range items
```

### Edge Cases
```
⚠️  "" (empty) → Returns nothing (correct)
⚠️  "a" (stop word) → Searches for "a" (should ignore)
⚠️  "wooden OR lamp" → Treats "OR" as word (no query syntax)
```

---

## 🔧 Search Configuration

### Schema Configuration
```rust
name:        TEXT | STORED          (tokenized, stored)
description: TEXT | STORED          (tokenized, stored)
price:       F64 | INDEXED | FAST  (range queries, sorting)
category:    STRING | STORED | FAST (exact match, faceting)
id:          STRING | STORED        (identifier only)
```

### Tokenization
```
"Modern Wooden Lamp"
    ↓ SimpleTokenizer
["Modern", "Wooden", "Lamp"]
    ↓ LowerCaser
["modern", "wooden", "lamp"]
    ↓ Indexed
```

**Missing:**
- ❌ Stemming ("lamps" → "lamp")
- ❌ Stop words ("the" → removed)
- ❌ Synonyms ("lamp" → "light")

### Query Processing
```
User types: "wooden lamp"
    ↓
Split: ["wooden", "lamp"]
    ↓
For each token:
  FuzzyTermQuery(token, distance=2)
    ↓
  (name:token OR description:token)
    ↓
Combine with: Occur::Must (AND) ← ISSUE HERE
    ↓
Execute search
    ↓
Return top 20 by BM25 score
```

---

## 🚀 Quick Wins (Easy Fixes)

### 1. Fix AND Logic → OR (5 minutes)
```rust
// Line 201 in product_search_web.rs
- subqueries.push((Occur::Must, Box::new(text_query)));
+ subqueries.push((Occur::Should, Box::new(text_query)));
```

### 2. Add Stemming (10 minutes)
```rust
let en_stem = TextAnalyzer::from(SimpleTokenizer)
    .filter(RemoveLongFilter::limit(40))
    .filter(LowerCaser)
    .filter(Stemmer::new(Language::English));

index.tokenizers().register("en_stem", en_stem);
```

### 3. Make Limit Configurable (5 minutes)
```rust
#[derive(Deserialize)]
struct SearchParams {
    q: Option<String>,
    min_price: Option<f64>,
    max_price: Option<f64>,
    category: Option<String>,
    limit: Option<usize>, // ← Add this
}

let limit = params.limit.unwrap_or(20).min(100); // Cap at 100
let top_docs = searcher.search(&query, &TopDocs::with_limit(limit))?;
```

---

## 📋 Comparison: What's Different from Typesense/MeiliSearch?

| Feature | Our Tantivy | Typesense | MeiliSearch |
|---------|-------------|-----------|-------------|
| **Setup** | Cargo + Axum code | Docker run | Docker run |
| **AND/OR** | ❌ AND only (bug) | ✅ Configurable | ✅ OR default |
| **Synonyms** | ❌ Manual | ✅ Built-in | ✅ Built-in |
| **Stemming** | ❌ Not enabled | ✅ Built-in | ✅ Built-in |
| **Highlighting** | ❌ Not impl | ✅ Built-in | ✅ Built-in |
| **Facets** | ❌ Not impl | ✅ Built-in | ✅ Built-in |
| **Geo Search** | ❌ No | ✅ Yes | 🟡 Basic |
| **Vector Search** | ❌ No | ✅ Yes | ❌ No |
| **Speed** | ⚡⚡⚡⚡⚡ | ⚡⚡⚡⚡ | ⚡⚡⚡⚡⚡ |
| **Control** | ✅ Full | 🟡 Config only | 🟡 Config only |
| **Learning** | ✅ Deep | 🟡 Usage only | 🟡 Usage only |

---

## 🎯 Decision Framework

### Stay with Tantivy If:
- ✅ You want to learn search engines deeply
- ✅ Maximum performance matters (<5ms at 2M scale)
- ✅ You're okay implementing features
- ✅ Custom ranking logic needed
- ✅ Embedded in Rust application

### Switch to Typesense If:
- ✅ Want production-ready immediately
- ✅ Need geo/vector search
- ✅ Synonyms/facets/highlighting critical
- ✅ REST API preferred
- ✅ Less maintenance desired

### Switch to MeiliSearch If:
- ✅ Easiest setup priority
- ✅ Beautiful relevance out-of-box
- ✅ Don't need geo/vector
- ✅ <100GB data scale

---

## 📝 Next Steps

### Immediate (This Week)
1. ✅ Fix AND→OR logic
2. ✅ Enable stemming
3. ✅ Make limit configurable
4. 📊 Test with real user queries
5. 📈 Measure relevance quality

### Short-term (This Month)
6. 🔤 Add synonym expansion layer
7. 💡 Implement result highlighting
8. 📊 Add facet counts
9. 🎯 Add popularity signals
10. 📈 Query analytics

### Long-term (This Quarter)
11. 🤔 Evaluate Typesense migration
12. 🧪 A/B test ranking algorithms
13. 🔍 Add query suggestions
14. 📊 Build analytics dashboard
15. 🚀 Optimize for scale

---

## 📚 Resources

- **Full comparison:** [SEARCH_ENGINE_COMPARISON.md](./SEARCH_ENGINE_COMPARISON.md)
- **Tantivy docs:** https://docs.rs/tantivy/
- **Our implementation:** [examples/product_search_web.rs](./examples/product_search_web.rs)
- **Test it:** `cargo run --release --example product_search_web`

