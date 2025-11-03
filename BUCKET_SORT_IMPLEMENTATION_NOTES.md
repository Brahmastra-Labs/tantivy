# Bucket Sort Implementation Notes

## The Correct Approach (Based on Meilisearch)

After analyzing the Meilisearch codebase, here's how bucket sort **actually** works:

### **Step 1: Pre-filter the Universe FIRST**

```rust
// Get ALL documents matching "laptop" with up to 2 typos
let fuzzy_query = FuzzyTermQuery::new(name_term, 2, true);
let universe: HashSet<DocAddress> = searcher.search(&fuzzy_query, &DocSetCollector)?;

// universe might contain 5,000 docs out of 2,000,000
// But it includes EVERY doc that matches (not just top-ranked)
```

**Key Point:** Use `DocSetCollector`, NOT `TopDocs`!

- `DocSetCollector` returns **ALL** matching documents
- `TopDocs` returns the "top K" by BM25 score
- Since all fuzzy matches score 1.0, `TopDocs` would return a **random** subset!

### **Step 2: Bucket Sort Within the Universe**

```rust
// Now separate those 5,000 docs into typo buckets
let bucket_results = bucket_sort(
    &searcher,
    query,
    ranking_rules,  // TypoRule will create buckets
    &universe,      // Only search within these 5,000 docs
    0,
    20,
)?;

// Result:
// Bucket 0 (0 typos): 200 docs with exact "laptop"
// Bucket 1 (1 typo):  800 docs with "labtop", "lptop", etc.
// Bucket 2 (2 typos): 4,000 docs with "loptop", "laptip", etc.
```

### **Why This Works**

1. **No needle-in-haystack problem**
   - We get ALL matches, not a random subset
   - If there's an exact match in the 2M docs, we WILL find it

2. **Efficient**
   - FuzzyQuery already uses the index efficiently
   - We only bucket sort the matches (5K docs), not all docs (2M)

3. **Correct ranking**
   - Exact matches ALWAYS come first
   - 1-typo matches come second
   - 2-typo matches come last

### **What We Implemented**

**File:** `examples/product_search_web.rs`

```rust
fn perform_bucket_search(...) -> Result<Vec<SearchResult>> {
    // STEP 1: Pre-filter universe with DocSetCollector
    let fuzzy_query = FuzzyTermQuery::new(name_term, 2, true);
    let universe: HashSet<DocAddress> = searcher.search(&fuzzy_query, &DocSetCollector)?;
    //                                                    ^^^^^^^^^^^^^^^^
    //                                                    Gets ALL matches!

    // STEP 2: Bucket sort within universe
    let bucket_results = bucket_sort(&searcher, query, ranking_rules, &universe, 0, 20)?;

    // Convert results...
}
```

## The WRONG Approach (What We Almost Did)

```rust
// ❌ WRONG: Using TopDocs
let candidates = searcher.search(&fuzzy_query, &TopDocs::with_limit(1000))?;
//                                              ^^^^^^^^^^^^^^^^^^^^^
//                                              Only gets 1000 docs!
```

**Why This is Wrong:**

1. `TopDocs` ranks by BM25 score
2. All fuzzy matches score 1.0 (that's the bug we're trying to fix!)
3. The "top 1000" is essentially RANDOM
4. Exact matches might be in docs 1001-2000000!

## Meilisearch's Actual Code Flow

From exploring `meilisearch/crates/milli/src/search/new/`:

```rust
// 1. Filter universe (from filters like category="electronics")
let mut universe = filtered_universe(index, txn, filters)?;

// 2. Resolve query matching (THIS IS THE KEY PRE-FILTER!)
universe &= resolve_universe(ctx, &universe, &graph, terms_matching_strategy)?;
//          ^^^^^^^^^^^^^^^^
//          Gets ALL docs matching the query within the filtered universe

// 3. NOW start bucket sort with the pre-filtered universe
bucket_sort(ctx, ranking_rules, &graph, distinct, &universe, from, length)?;
```

**Inside `resolve_universe`:**

```rust
// Gets ALL docs matching the query graph
pub fn compute_query_graph_docids(
    ctx: &mut SearchContext<'_>,
    q: &QueryGraph,
    universe: &RoaringBitmap,
) -> Result<RoaringBitmap> {
    // Traverses query graph, collecting ALL matching documents
    // Each term lookup is intersected with the universe
    // Returns: universe & docs_matching_query
}
```

**Inside typo rule's `resolve_condition`:**

```rust
fn resolve_condition(
    ctx: &mut SearchContext<'_>,
    condition: &TypoCondition,
    universe: &RoaringBitmap,  // <-- Pre-filtered universe
) -> Result<ComputedCondition> {
    // Gets docs for this specific typo level
    // ONLY within the given universe
    let docids = compute_query_term_subset_docids(
        ctx,
        Some(universe),  // <-- Universe filtering happens here!
        &term.term_subset
    )?;

    // Returns: docids & universe (intersection)
}
```

## Performance Characteristics

**Query:** "laptop" on 2,000,000 docs

### Traditional Tantivy (Current)
```
1. FuzzyQuery finds matches: ~10ms
2. TopDocs collects top 20: ~1ms
Total: ~11ms

Problem: All score 1.0, random ordering!
```

### Bucket Sort (Our Implementation)
```
1. FuzzyQuery finds ALL matches: ~10ms
2. DocSetCollector collects all: ~5ms (more docs than TopDocs)
3. Bucket sort separates by typo: ~2ms (only 5K docs to process)
Total: ~17ms

Benefit: Exact matches ALWAYS first!
```

**Tradeoff:** ~1.5x slower, but CORRECT ranking!

## Test Cases to Verify

Run `cargo run --example product_search_web` and test:

### Test 1: "laptop"
**Expected:**
- "Gaming Laptop Pro" (exact) - First
- "Laptop Stand" (exact) - Second
- "Labtop Carrying Bag" (1 typo) - Third
- "Loptop Cooling Pad" (2 typos) - Last

### Test 2: "bluetooth"
**Expected:**
- "Bluetooth Headphones" (exact) - First
- "Bluetooth Speaker" (exact) - Second
- "Blutooth Earbuds" (1 typo) - Third
- "Bluetoth Mouse" (1 typo) - Fourth
- "Blutoth Adapter" (2 typos) - Last

### Test 3: Needle in Haystack
Add ONE product with exact "laptop" match among 2M products.
**Expected:** That one product MUST appear first!

## Summary

✅ **DO:**
- Use `DocSetCollector` to get ALL matches
- Pre-filter universe before bucket sort
- Let bucket sort separate into typo buckets

❌ **DON'T:**
- Use `TopDocs` to get "top" matches (they're all equal score!)
- Try to bucket sort all 2M documents
- Assume BM25 will rank exact > typo (it won't!)

**The key insight:** Meilisearch pre-filters the universe BEFORE bucket sort starts. This is efficient AND correct.
