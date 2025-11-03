# Bucket Sort Testing Guide

## Quick Start
```bash
cargo run --example product_search_web
# Open http://localhost:3000
```

## Test Cases

### 🧪 TEST 1: Simple Query "laptop"

**Search for:** `laptop`

**Expected Bucket Sort Results (in order):**
1. ✅ **Bucket 0 (0 typos):**
   - "Gaming Laptop Pro 15-inch" - EXACT MATCH
   - "Laptop Stand Aluminum" - EXACT MATCH

2. ⚠️ **Bucket 1 (1 typo):**
   - "Labtop Carrying Bag" - typo: `labtop` (p→b substitution)

3. ❌ **Bucket 2 (2 typos):**
   - "Loptop Cooling Pad" - typo: `loptop` (a→o + deleted p)

**Traditional Search:**
- All products mixed together
- Order determined by BM25 (term frequency, document length, etc.)
- Typos might rank HIGHER than exact matches!

**What to Look For:**
- In Bucket Sort: Exact matches ALWAYS appear first
- In Traditional: Order is unpredictable, typos can appear anywhere
- Score details show "0 typos", "1 typos", "2 typos"

---

### 🧪 TEST 2: Query "bluetooth"

**Search for:** `bluetooth`

**Expected Bucket Sort Results:**
1. ✅ **Bucket 0 (0 typos):**
   - "Bluetooth Headphones Premium" - EXACT
   - "Bluetooth Speaker Portable" - EXACT

2. ⚠️ **Bucket 1 (1 typo):**
   - "Blutooth Earbuds Wireless" - missing 'e'
   - "Bluetoth Mouse Gaming" - missing 'o'

3. ❌ **Bucket 2 (2 typos):**
   - "Blutoth USB Adapter" - missing 'e' AND 'o'

**Why This Matters:**
This is the EXACT issue from GitHub #563! Traditional search gives all these the same score (1.0), making the ranking random.

---

### 🧪 TEST 3: Query "office"

**Search for:** `office`

**Expected Bucket Sort Results:**
1. ✅ **Bucket 0:**
   - "Office Chair Ergonomic" - EXACT
   - "Office Desk Modern" - EXACT

2. ⚠️ **Bucket 1:**
   - "Ofice Organizer Set" - missing second 'f'
   - "Offce Supplies Bundle" - missing 'i'

**Traditional Search Problem:**
The organizer and supplies might rank HIGHER than the chair/desk due to:
- Shorter document length
- Higher term frequency
- Other BM25 factors

---

### 🧪 TEST 4: Query "desk"

**Search for:** `desk`

**Expected Bucket Sort Results:**
1. ✅ **Bucket 0:**
   - "Modern Desk Lamp LED"
   - "Desk Organizer Wooden"

2. ⚠️ **Bucket 1:**
   - "Deks Light Adjustable" - transposition error (e and s swapped)

**Note:** Currently only searches for the first word, so "desk lamp" would search for "desk"

---

### 🧪 TEST 5: Query "awesome"

**Search for:** `awesome`

**Expected Bucket Sort Results:**
1. ✅ **Bucket 0:**
   - "Awesome Gaming Chair RGB"

2. ⚠️ **Bucket 1:**
   - "Awsome Backpack Travel" - missing middle 'e'

3. ❌ **Bucket 2:**
   - "Awsom Poster Collection" - missing BOTH 'e's

**Why Test This:**
Less common words like "awesome" are more likely to be misspelled. Bucket sort ensures users still get the exact matches first.

---

## Visual Indicators

When viewing results, look for these badges:

- **🎯 0 typos** - Perfect match (Bucket 0)
- **🎯 1 typos** - One typo (Bucket 1)
- **🎯 2 typos** - Two typos (Bucket 2)
- **✨ Bucket** - Using bucket sort
- **🔎 Traditional** - Using traditional BM25

---

## Key Differences

### Traditional Search (BM25)
```
Results might be:
1. Blutooth Earbuds (1 typo) - Score: 1.0
2. Bluetooth Headphones (0 typos) - Score: 1.0
3. Bluetoth Mouse (1 typo) - Score: 1.0
4. Bluetooth Speaker (0 typos) - Score: 1.0
```
❌ **Problem:** All score 1.0, order is unpredictable!

### Bucket Sort
```
Results ALWAYS in this order:
1. Bluetooth Headphones (0 typos) ← Bucket 0
2. Bluetooth Speaker (0 typos) ← Bucket 0
3. Blutooth Earbuds (1 typo) ← Bucket 1
4. Bluetoth Mouse (1 typo) ← Bucket 1
```
✅ **Solution:** Exact matches ALWAYS come first!

---

## Implementation Status

### ✅ Implemented
- [x] Basic bucket sort infrastructure
- [x] TypoRule (0, 1, 2 typo buckets)
- [x] Single-term queries
- [x] Web UI toggle between modes
- [x] Score detail display
- [x] Test products with known typos

### 🚧 Limitations (Future Work)
- [ ] Multi-term queries (currently only uses first word)
- [ ] Other ranking rules (Words, Proximity, Attribute)
- [ ] Price/category filters in bucket search
- [ ] Performance optimization for large result sets

---

## Success Criteria

When you run the web UI and toggle between modes:

**Traditional Search:**
- ❌ Typos appear mixed with exact matches
- ❌ Order changes between searches
- ❌ No clear indication of why results are ordered

**Bucket Sort:**
- ✅ Exact matches ALWAYS at the top
- ✅ 1-typo matches in the middle
- ✅ 2-typo matches at the bottom
- ✅ Clear "0 typos", "1 typos" labels
- ✅ Consistent ordering every time

---

## Troubleshooting

**"No results with bucket search"**
- Check if query is empty
- Verify products with that name exist
- Check console for errors

**"Bucket search seems slow"**
- Normal for first search (building universe)
- Should be fast (<100ms) after first search
- We narrow to 1000 candidates before bucket sorting

**"Score shows 0.0 for bucket search"**
- This is expected! Bucket sort doesn't use numeric scores
- Look at the "🎯 X typos" badge instead
