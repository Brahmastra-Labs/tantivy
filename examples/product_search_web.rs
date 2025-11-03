// # Product Search Web UI
//
// A standalone web application with live search functionality.
// Just run this and open http://localhost:3000 in your browser!
//
// Features:
// - Live search as you type
// - Fuzzy matching
// - Price range filtering
// - Category filtering
// - Clean, modern UI

use axum::{
    extract::{Query, State},
    response::{Html, IntoResponse},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::ops::Bound;
use std::sync::Arc;
use tantivy::collector::{TopDocs, DocSetCollector};
use tantivy::query::{BooleanQuery, FuzzyTermQuery, Occur, Query as TantivyQuery, RangeQuery, TermQuery, PhraseQuery};
use tantivy::schema::*;
use tantivy::{doc, DocAddress, Index, IndexReader, IndexWriter, ReloadPolicy, Term, TantivyDocument};
use tempfile::TempDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Product {
    id: String,
    name: String,
    description: String,
    price: f64,
    category: String,
}

#[derive(Clone)]
struct AppState {
    reader: Arc<IndexReader>,
    schema: Arc<Schema>,
}

#[derive(Debug, Deserialize)]
struct SearchParams {
    q: Option<String>,
    min_price: Option<f64>,
    max_price: Option<f64>,
    category: Option<String>,
    mode: Option<String>, // "bucket" or "traditional"
}

#[derive(Debug, Deserialize, Serialize)]
struct QueryTerm {
    text: String,
    fields: Vec<String>, // ["name", "description", or both]
    operator: String, // "AND", "OR", "NOT"
    is_phrase: bool,
    fuzzy: bool,
    fuzzy_distance: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct AdvancedSearchRequest {
    terms: Vec<QueryTerm>,
    min_price: Option<f64>,
    max_price: Option<f64>,
    category: Option<String>,
    mode: Option<String>,
}

#[derive(Debug, Serialize)]
struct SearchResult {
    id: String,
    name: String,
    description: String,
    price: f64,
    category: String,
    score: f32,
    search_mode: String,
    score_details: Option<String>, // For bucket search
}

#[tokio::main]
async fn main() -> tantivy::Result<()> {
    println!("🔍 Product Search Web UI - MASSIVE SCALE TEST");
    println!("Initializing search engine with 2 MILLION products...\n");

    // Create index and load products
    let (reader, schema) = init_search_engine()?;

    println!("✅ Ready!");
    println!("🌐 Open your browser to: http://localhost:3000\n");

    // Create app state
    let state = AppState {
        reader: Arc::new(reader),
        schema: Arc::new(schema),
    };

    // Build router
    let app = Router::new()
        .route("/", get(index_handler))
        .route("/api/search", get(search_handler))
        .route("/api/advanced-search", post(advanced_search_handler))
        .with_state(state);

    // Start server
    let addr = SocketAddr::from(([127, 0, 0, 1], 3000));
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();

    println!("🚀 Server running on http://localhost:3000");
    println!("   Press Ctrl+C to stop\n");

    axum::serve(listener, app).await.unwrap();

    Ok(())
}

fn init_search_engine() -> tantivy::Result<(IndexReader, Schema)> {
    // Create temporary directory for the index
    let index_path = TempDir::new()?;

    // Define schema
    let mut schema_builder = Schema::builder();
    let id = schema_builder.add_text_field("id", STRING | STORED);
    let name = schema_builder.add_text_field("name", TEXT | STORED);
    let description = schema_builder.add_text_field("description", TEXT | STORED);
    let price = schema_builder.add_f64_field("price", INDEXED | STORED | FAST);
    let category = schema_builder.add_text_field("category", STRING | STORED | FAST);

    let schema = schema_builder.build();

    // Create index
    let index = Index::create_in_dir(&index_path, schema.clone())?;
    let mut index_writer: IndexWriter = index.writer(50_000_000)?;

    // Generate and index products
    println!("📦 Generating 2,000,000 products...");
    let start = std::time::Instant::now();
    let mut products = generate_products(2_000_000);

    // Add specific demo products to highlight ranking issues
    add_demo_products(&mut products);

    let gen_time = start.elapsed();
    println!("   Generated in {:?}", gen_time);
    println!("   Including {} demo products to highlight ranking issues", products.len() - 2_000_000);

    for product in &products {
        index_writer.add_document(doc!(
            id => product.id.clone(),
            name => product.name.clone(),
            description => product.description.clone(),
            price => product.price,
            category => product.category.clone(),
        ))?;
    }
    index_writer.commit()?;

    // Create reader
    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::OnCommitWithDelay)
        .try_into()?;

    Ok((reader, schema))
}

async fn index_handler() -> impl IntoResponse {
    Html(HTML_CONTENT)
}

async fn search_handler(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Json<Vec<SearchResult>> {
    let query = params.q.unwrap_or_default();

    // If query is empty and no filters, return empty results
    if query.is_empty() && params.min_price.is_none() && params.max_price.is_none() && params.category.is_none() {
        return Json(vec![]);
    }

    let mode = params.mode.as_deref().unwrap_or("traditional");

    let results = perform_search(
        &state.reader,
        &state.schema,
        &query,
        params.min_price,
        params.max_price,
        params.category.as_deref(),
        mode,
    )
    .unwrap_or_default();

    Json(results)
}

async fn advanced_search_handler(
    State(state): State<AppState>,
    Json(request): Json<AdvancedSearchRequest>,
) -> Json<Vec<SearchResult>> {
    if request.terms.is_empty() && request.min_price.is_none() && request.max_price.is_none() && request.category.is_none() {
        return Json(vec![]);
    }

    let mode = request.mode.as_deref().unwrap_or("traditional");

    let results = perform_advanced_search(
        &state.reader,
        &state.schema,
        &request.terms,
        request.min_price,
        request.max_price,
        request.category.as_deref(),
        mode,
    )
    .unwrap_or_default();

    Json(results)
}

fn perform_search(
    reader: &IndexReader,
    schema: &Schema,
    query_str: &str,
    min_price: Option<f64>,
    max_price: Option<f64>,
    category_filter: Option<&str>,
    mode: &str,
) -> tantivy::Result<Vec<SearchResult>> {
    if mode == "bucket" {
        perform_bucket_search(reader, schema, query_str, min_price, max_price, category_filter)
    } else {
        perform_traditional_search(reader, schema, query_str, min_price, max_price, category_filter)
    }
}

fn perform_bucket_search(
    reader: &IndexReader,
    schema: &Schema,
    query_str: &str,
    _min_price: Option<f64>,
    _max_price: Option<f64>,
    _category_filter: Option<&str>,
) -> tantivy::Result<Vec<SearchResult>> {
    use tantivy::search::{bucket_sort, QueryGraph, TypoRule, BoxRankingRule, ScoreDetails};
    use std::collections::HashSet;

    let searcher = reader.searcher();
    let name_field = schema.get_field("name").unwrap();
    let description_field = schema.get_field("description").unwrap();
    let price_field = schema.get_field("price").unwrap();
    let category_field = schema.get_field("category").unwrap();
    let id_field = schema.get_field("id").unwrap();

    // STEP 1: Pre-filter universe - Get ALL documents matching query with fuzzy
    // This is how Meilisearch does it: filter first, then bucket sort!
    let first_term = query_str.split_whitespace().next().unwrap_or(query_str);
    let name_term = Term::from_field_text(name_field, first_term);
    let fuzzy_query = FuzzyTermQuery::new(name_term, 2, true);

    // Get ALL matching documents (not just top K!)
    // DocSetCollector returns every doc that matches, regardless of score
    let universe: HashSet<DocAddress> = searcher.search(&fuzzy_query, &DocSetCollector)?;

    if universe.is_empty() {
        return Ok(vec![]);
    }

    // STEP 2: Build query graph and apply bucket sort to ALL matching docs
    // Bucket sort will separate them into 0-typo, 1-typo, 2-typo buckets
    let query = QueryGraph::from_query_string(first_term, name_field);

    // Create ranking rules
    let ranking_rules: Vec<BoxRankingRule<QueryGraph>> = vec![
        Box::new(TypoRule::new(2)),
    ];

    // Execute bucket sort on the narrowed-down candidates
    let bucket_results = bucket_sort(
        &searcher,
        query,
        ranking_rules,
        &universe,
        0,
        20,
    )?;

    // Convert to SearchResult
    let mut results = Vec::new();
    for (doc_addr, scores) in bucket_results.doc_addresses.iter().zip(&bucket_results.scores) {
        let retrieved_doc: tantivy::TantivyDocument = searcher.doc(*doc_addr)?;

        // Format score details
        let score_str = scores.iter().map(|s| match s {
            ScoreDetails::Typo(t) => format!("{} typos", t.typo_count),
            ScoreDetails::Words(w) => format!("{}/{} words", w.matching_words, w.max_matching_words),
            _ => "other".to_string(),
        }).collect::<Vec<_>>().join(", ");

        let result = SearchResult {
            id: retrieved_doc
                .get_first(id_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            name: retrieved_doc
                .get_first(name_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            description: retrieved_doc
                .get_first(description_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            price: retrieved_doc
                .get_first(price_field)
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            category: retrieved_doc
                .get_first(category_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            score: 0.0,  // Bucket sort doesn't use numeric scores
            search_mode: "bucket".to_string(),
            score_details: Some(score_str),
        };

        results.push(result);
    }

    Ok(results)
}

fn perform_traditional_search(
    reader: &IndexReader,
    schema: &Schema,
    query_str: &str,
    min_price: Option<f64>,
    max_price: Option<f64>,
    category_filter: Option<&str>,
) -> tantivy::Result<Vec<SearchResult>> {
    let searcher = reader.searcher();
    let name_field = schema.get_field("name").unwrap();
    let description_field = schema.get_field("description").unwrap();
    let price_field = schema.get_field("price").unwrap();
    let category_field = schema.get_field("category").unwrap();
    let id_field = schema.get_field("id").unwrap();

    let mut subqueries: Vec<(Occur, Box<dyn TantivyQuery>)> = Vec::new();

    // Add text search if query is not empty
    if !query_str.is_empty() {
        for term_str in query_str.split_whitespace() {
            let name_term = Term::from_field_text(name_field, term_str);
            let name_query = FuzzyTermQuery::new(name_term, 2, true);

            let desc_term = Term::from_field_text(description_field, term_str);
            let desc_query = FuzzyTermQuery::new(desc_term, 2, true);

            let text_query = BooleanQuery::new(vec![
                (Occur::Should, Box::new(name_query) as Box<dyn TantivyQuery>),
                (Occur::Should, Box::new(desc_query) as Box<dyn TantivyQuery>),
            ]);

            // Changed from Occur::Must to Occur::Should for OR behavior
            // This allows documents matching ANY term, not ALL terms
            // Documents with more matching terms will score higher naturally
            subqueries.push((Occur::Should, Box::new(text_query)));
        }
    }

    // Add price range filter
    if min_price.is_some() || max_price.is_some() {
        let lower_bound = match min_price {
            Some(p) => Bound::Included(Term::from_field_f64(price_field, p)),
            None => Bound::Unbounded,
        };
        let upper_bound = match max_price {
            Some(p) => Bound::Included(Term::from_field_f64(price_field, p)),
            None => Bound::Unbounded,
        };

        let price_range = RangeQuery::new(lower_bound, upper_bound);
        subqueries.push((Occur::Must, Box::new(price_range)));
    }

    // Add category filter
    if let Some(cat) = category_filter {
        let category_term = Term::from_field_text(category_field, cat);
        let category_query = TermQuery::new(category_term, IndexRecordOption::Basic);
        subqueries.push((Occur::Must, Box::new(category_query)));
    }

    if subqueries.is_empty() {
        return Ok(vec![]);
    }

    let final_query = BooleanQuery::new(subqueries);
    let top_docs = searcher.search(&final_query, &TopDocs::with_limit(20))?;

    let mut results = Vec::new();
    for (score, doc_address) in top_docs {
        let retrieved_doc: TantivyDocument = searcher.doc(doc_address)?;

        let result = SearchResult {
            id: retrieved_doc
                .get_first(id_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            name: retrieved_doc
                .get_first(name_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            description: retrieved_doc
                .get_first(description_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            price: retrieved_doc
                .get_first(price_field)
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            category: retrieved_doc
                .get_first(category_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            score,
            search_mode: "traditional".to_string(),
            score_details: None,
        };

        results.push(result);
    }

    Ok(results)
}

fn perform_advanced_search(
    reader: &IndexReader,
    schema: &Schema,
    terms: &[QueryTerm],
    min_price: Option<f64>,
    max_price: Option<f64>,
    category_filter: Option<&str>,
    mode: &str,
) -> tantivy::Result<Vec<SearchResult>> {
    let searcher = reader.searcher();
    let name_field = schema.get_field("name").unwrap();
    let description_field = schema.get_field("description").unwrap();
    let price_field = schema.get_field("price").unwrap();
    let category_field = schema.get_field("category").unwrap();
    let id_field = schema.get_field("id").unwrap();

    let mut subqueries: Vec<(Occur, Box<dyn TantivyQuery>)> = Vec::new();

    // Build queries from terms
    for term in terms {
        if term.text.is_empty() {
            continue;
        }

        let occur = match term.operator.as_str() {
            "AND" => Occur::Must,
            "OR" => Occur::Should,
            "NOT" => Occur::MustNot,
            _ => Occur::Should,
        };

        // Determine which fields to search
        let search_fields: Vec<Field> = if term.fields.is_empty() {
            vec![name_field, description_field]
        } else {
            term.fields.iter().filter_map(|f| {
                match f.as_str() {
                    "name" => Some(name_field),
                    "description" => Some(description_field),
                    _ => None,
                }
            }).collect()
        };

        if search_fields.is_empty() {
            continue;
        }

        // Build the query based on type
        let field_queries: Vec<Box<dyn TantivyQuery>> = search_fields.iter().map(|&field| {
            if term.is_phrase {
                // Phrase query - split text into words
                let words: Vec<&str> = term.text.split_whitespace().collect();
                let phrase_terms: Vec<Term> = words.iter()
                    .map(|word| Term::from_field_text(field, word))
                    .collect();
                Box::new(PhraseQuery::new(phrase_terms)) as Box<dyn TantivyQuery>
            } else if term.fuzzy {
                // Fuzzy query
                let distance = term.fuzzy_distance.unwrap_or(2);
                let term_obj = Term::from_field_text(field, &term.text);
                Box::new(FuzzyTermQuery::new(term_obj, distance, true)) as Box<dyn TantivyQuery>
            } else {
                // Exact term query
                let term_obj = Term::from_field_text(field, &term.text);
                Box::new(TermQuery::new(term_obj, IndexRecordOption::Basic)) as Box<dyn TantivyQuery>
            }
        }).collect();

        // If multiple fields, combine with OR
        let term_query: Box<dyn TantivyQuery> = if field_queries.len() > 1 {
            Box::new(BooleanQuery::new(
                field_queries.into_iter()
                    .map(|q| (Occur::Should, q))
                    .collect()
            ))
        } else {
            field_queries.into_iter().next().unwrap()
        };

        subqueries.push((occur, term_query));
    }

    // Add price range filter
    if min_price.is_some() || max_price.is_some() {
        let lower_bound = match min_price {
            Some(p) => Bound::Included(Term::from_field_f64(price_field, p)),
            None => Bound::Unbounded,
        };
        let upper_bound = match max_price {
            Some(p) => Bound::Included(Term::from_field_f64(price_field, p)),
            None => Bound::Unbounded,
        };

        let price_range = RangeQuery::new(lower_bound, upper_bound);
        subqueries.push((Occur::Must, Box::new(price_range)));
    }

    // Add category filter
    if let Some(cat) = category_filter {
        let category_term = Term::from_field_text(category_field, cat);
        let category_query = TermQuery::new(category_term, IndexRecordOption::Basic);
        subqueries.push((Occur::Must, Box::new(category_query)));
    }

    if subqueries.is_empty() {
        return Ok(vec![]);
    }

    let final_query = BooleanQuery::new(subqueries);
    let top_docs = searcher.search(&final_query, &TopDocs::with_limit(20))?;

    let mut results = Vec::new();
    for (score, doc_address) in top_docs {
        let retrieved_doc: TantivyDocument = searcher.doc(doc_address)?;

        let result = SearchResult {
            id: retrieved_doc
                .get_first(id_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            name: retrieved_doc
                .get_first(name_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            description: retrieved_doc
                .get_first(description_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            price: retrieved_doc
                .get_first(price_field)
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            category: retrieved_doc
                .get_first(category_field)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            score,
            search_mode: mode.to_string(),
            score_details: None,
        };

        results.push(result);
    }

    Ok(results)
}

/// Add specific demo products that highlight ranking issues
fn add_demo_products(products: &mut Vec<Product>) {
    println!("\n📋 ADDING EXPLICIT TEST CASES:");
    println!("================================================");

    // ========================================
    // TEST CASE 1: Simple Query "laptop"
    // ========================================
    println!("\n🔬 TEST CASE 1: Query 'laptop'");
    println!("Expected Bucket Sort Behavior:");
    println!("  Bucket 0 (0 typos): 'Laptop' (exact!), 'Gaming Laptop Pro', 'Laptop Stand'");
    println!("  Bucket 1 (1 typo):  'Labtop Carrying Bag' (typo: labtop)");
    println!("  Bucket 2 (2 typos): 'Loptop Cooling Pad' (typo: loptop)");
    println!("Traditional Search: All mixed together by BM25 score");

    products.push(Product {
        id: "test_laptop_exact_simple".to_string(),
        name: "Laptop".to_string(), // SIMPLEST EXACT MATCH - Should be FIRST!
        description: "A laptop computer.".to_string(),
        price: 899.99,
        category: "test_laptop".to_string(),
    });

    products.push(Product {
        id: "test_laptop_exact_1".to_string(),
        name: "Gaming Laptop Pro 15-inch".to_string(),
        description: "High-performance laptop with RTX graphics.".to_string(),
        price: 1299.99,
        category: "test_laptop".to_string(),
    });

    products.push(Product {
        id: "test_laptop_exact_2".to_string(),
        name: "Laptop Stand Aluminum".to_string(),
        description: "Ergonomic stand for your laptop computer.".to_string(),
        price: 39.99,
        category: "test_laptop".to_string(),
    });

    products.push(Product {
        id: "test_laptop_1typo".to_string(),
        name: "Labtop Carrying Bag".to_string(), // TYPO: "Labtop" (1 edit: p->b)
        description: "Protective carrying case for laptops.".to_string(),
        price: 29.99,
        category: "test_laptop".to_string(),
    });

    products.push(Product {
        id: "test_laptop_2typo".to_string(),
        name: "Loptop Cooling Pad".to_string(), // TYPO: "Loptop" (2 edits: a->o, p->missing)
        description: "Keep your laptop cool during intensive tasks.".to_string(),
        price: 24.99,
        category: "test_laptop".to_string(),
    });

    // ========================================
    // TEST CASE 2: Query "bluetooth"
    // ========================================
    println!("\n🔬 TEST CASE 2: Query 'bluetooth'");
    println!("Expected Bucket Sort Behavior:");
    println!("  Bucket 0 (0 typos): 'Bluetooth Headphones', 'Bluetooth Speaker'");
    println!("  Bucket 1 (1 typo):  'Blutooth Earbuds' (missing e), 'Bluetoth Mouse' (missing o)");
    println!("  Bucket 2 (2 typos): 'Blutoth Adapter' (missing e and o)");
    println!("Traditional Search: All score similarly, order unpredictable");

    products.push(Product {
        id: "test_bt_exact_1".to_string(),
        name: "Bluetooth Headphones Premium".to_string(),
        description: "Wireless bluetooth headphones with noise cancellation.".to_string(),
        price: 199.99,
        category: "test_bluetooth".to_string(),
    });

    products.push(Product {
        id: "test_bt_exact_2".to_string(),
        name: "Bluetooth Speaker Portable".to_string(),
        description: "Compact bluetooth speaker with amazing sound.".to_string(),
        price: 79.99,
        category: "test_bluetooth".to_string(),
    });

    products.push(Product {
        id: "test_bt_1typo_a".to_string(),
        name: "Blutooth Earbuds Wireless".to_string(), // TYPO: missing 'e'
        description: "Affordable wireless earbuds.".to_string(),
        price: 49.99,
        category: "test_bluetooth".to_string(),
    });

    products.push(Product {
        id: "test_bt_1typo_b".to_string(),
        name: "Bluetoth Mouse Gaming".to_string(), // TYPO: missing 'o'
        description: "Wireless gaming mouse.".to_string(),
        price: 59.99,
        category: "test_bluetooth".to_string(),
    });

    products.push(Product {
        id: "test_bt_2typo".to_string(),
        name: "Blutoth USB Adapter".to_string(), // TYPO: missing 'e' and 'o'
        description: "Add bluetooth connectivity to any device.".to_string(),
        price: 19.99,
        category: "test_bluetooth".to_string(),
    });

    // ========================================
    // TEST CASE 3: Query "office"
    // ========================================
    println!("\n🔬 TEST CASE 3: Query 'office'");
    println!("Expected Bucket Sort Behavior:");
    println!("  Bucket 0 (0 typos): 'Office Chair', 'Office Desk'");
    println!("  Bucket 1 (1 typo):  'Ofice Organizer' (missing f), 'Offce Supplies' (missing i)");
    println!("Traditional Search: Typos might rank higher due to other factors");

    products.push(Product {
        id: "test_office_exact_1".to_string(),
        name: "Office Chair Ergonomic".to_string(),
        description: "Comfortable office chair with lumbar support.".to_string(),
        price: 299.99,
        category: "test_office".to_string(),
    });

    products.push(Product {
        id: "test_office_exact_2".to_string(),
        name: "Office Desk Modern".to_string(),
        description: "Spacious modern desk for your office.".to_string(),
        price: 449.99,
        category: "test_office".to_string(),
    });

    products.push(Product {
        id: "test_office_1typo_a".to_string(),
        name: "Ofice Organizer Set".to_string(), // TYPO: missing second 'f'
        description: "Keep your office supplies organized.".to_string(),
        price: 24.99,
        category: "test_office".to_string(),
    });

    products.push(Product {
        id: "test_office_1typo_b".to_string(),
        name: "Offce Supplies Bundle".to_string(), // TYPO: missing 'i'
        description: "Complete bundle of office essentials.".to_string(),
        price: 89.99,
        category: "test_office".to_string(),
    });

    // ========================================
    // TEST CASE 4: Query "desk lamp"
    // ========================================
    println!("\n🔬 TEST CASE 4: Multi-word Query 'desk lamp'");
    println!("Expected Bucket Sort Behavior:");
    println!("  Searches for 'desk' first (due to current single-term limitation)");
    println!("  Bucket 0 (0 typos): 'Modern Desk Lamp', 'Desk Organizer'");
    println!("  Bucket 1 (1 typo):  'Deks Light' (typo: deks)");
    println!("NOTE: Full multi-term support would rank 'desk lamp' > 'desk' only matches");

    products.push(Product {
        id: "test_desk_exact_1".to_string(),
        name: "Modern Desk Lamp LED".to_string(),
        description: "Adjustable desk lamp with LED light.".to_string(),
        price: 45.99,
        category: "test_desk".to_string(),
    });

    products.push(Product {
        id: "test_desk_exact_2".to_string(),
        name: "Desk Organizer Wooden".to_string(),
        description: "Beautiful wooden desk organizer.".to_string(),
        price: 34.99,
        category: "test_desk".to_string(),
    });

    products.push(Product {
        id: "test_desk_1typo".to_string(),
        name: "Deks Light Adjustable".to_string(), // TYPO: "Deks" (transposition: sk)
        description: "Flexible desk lighting solution.".to_string(),
        price: 39.99,
        category: "test_desk".to_string(),
    });

    // ========================================
    // TEST CASE 5: Query "awesome"
    // ========================================
    println!("\n🔬 TEST CASE 5: Query 'awesome' (tests less common words)");
    println!("Expected Bucket Sort Behavior:");
    println!("  Bucket 0 (0 typos): 'Awesome Gaming Chair'");
    println!("  Bucket 1 (1 typo):  'Awsome Backpack' (missing e)");
    println!("  Bucket 2 (2 typos): 'Awsom Poster' (missing e and e)");

    products.push(Product {
        id: "test_awesome_exact".to_string(),
        name: "Awesome Gaming Chair RGB".to_string(),
        description: "An awesome chair for gamers.".to_string(),
        price: 349.99,
        category: "test_awesome".to_string(),
    });

    products.push(Product {
        id: "test_awesome_1typo".to_string(),
        name: "Awsome Backpack Travel".to_string(), // TYPO: missing middle 'e'
        description: "Travel backpack with many compartments.".to_string(),
        price: 79.99,
        category: "test_awesome".to_string(),
    });

    products.push(Product {
        id: "test_awesome_2typo".to_string(),
        name: "Awsom Poster Collection".to_string(), // TYPO: missing both 'e's
        description: "Collection of motivational posters.".to_string(),
        price: 29.99,
        category: "test_awesome".to_string(),
    });

    println!("\n================================================");
    println!("✅ Added {} explicit test products\n", 22);

    // Issue #1: Typo matches score the same as exact matches
    // These products will demonstrate the fuzzy matching problem

    // Perfect match products
    products.push(Product {
        id: "demo_1".to_string(),
        name: "Wireless Bluetooth Headphones".to_string(),
        description: "Premium wireless bluetooth headphones with noise cancellation. Perfect for music lovers.".to_string(),
        price: 99.99,
        category: "demo_typo_issue".to_string(),
    });

    products.push(Product {
        id: "demo_2".to_string(),
        name: "Bluetooth Speaker System".to_string(),
        description: "High-quality bluetooth speaker with amazing sound.".to_string(),
        price: 149.99,
        category: "demo_typo_issue".to_string(),
    });

    // Products with common typos in the name (these will match fuzzy searches)
    products.push(Product {
        id: "demo_3".to_string(),
        name: "Blutooth Wireless Earbuds".to_string(), // TYPO: "Blutooth"
        description: "Affordable wireless earbuds with decent battery life.".to_string(),
        price: 49.99,
        category: "demo_typo_issue".to_string(),
    });

    products.push(Product {
        id: "demo_4".to_string(),
        name: "Bluetoth Smart Speaker".to_string(), // TYPO: "Bluetoth"
        description: "Smart speaker with voice assistant support.".to_string(),
        price: 79.99,
        category: "demo_typo_issue".to_string(),
    });

    products.push(Product {
        id: "demo_5".to_string(),
        name: "Bluethooth Car Kit".to_string(), // TYPO: "Bluethooth"
        description: "Hands-free bluetooth car kit for safe driving.".to_string(),
        price: 39.99,
        category: "demo_typo_issue".to_string(),
    });

    // Issue #2: Single term vs multi-term relevance
    products.push(Product {
        id: "demo_6".to_string(),
        name: "Modern Wooden Lamp with Adjustable Brightness".to_string(),
        description: "Beautiful modern wooden lamp, handcrafted from sustainable oak. Perfect for bedrooms.".to_string(),
        price: 89.99,
        category: "demo_relevance".to_string(),
    });

    products.push(Product {
        id: "demo_7".to_string(),
        name: "Wooden Dining Chair".to_string(),
        description: "Sturdy wooden chair with comfortable padding.".to_string(),
        price: 129.99,
        category: "demo_relevance".to_string(),
    });

    products.push(Product {
        id: "demo_8".to_string(),
        name: "Modern Floor Lamp".to_string(),
        description: "Contemporary floor lamp with sleek metal design.".to_string(),
        price: 149.99,
        category: "demo_relevance".to_string(),
    });

    // Issue #3: Exact vs prefix vs fuzzy
    products.push(Product {
        id: "demo_9".to_string(),
        name: "Laptop Computer - 15 inch Display".to_string(),
        description: "High-performance laptop computer for professionals.".to_string(),
        price: 999.99,
        category: "demo_matching".to_string(),
    });

    products.push(Product {
        id: "demo_10".to_string(),
        name: "Labtop Carrying Case".to_string(), // TYPO: "Labtop"
        description: "Protective case for your laptop.".to_string(),
        price: 29.99,
        category: "demo_matching".to_string(),
    });

    products.push(Product {
        id: "demo_11".to_string(),
        name: "Laptops and Tablets Bundle".to_string(),
        description: "Great bundle deal on laptops and tablets.".to_string(),
        price: 1499.99,
        category: "demo_matching".to_string(),
    });

    // Issue #4: Common misspellings
    products.push(Product {
        id: "demo_12".to_string(),
        name: "Comfortable Office Chair with Lumbar Support".to_string(),
        description: "Ergonomic office chair designed for long work sessions.".to_string(),
        price: 299.99,
        category: "demo_typo_issue".to_string(),
    });

    products.push(Product {
        id: "demo_13".to_string(),
        name: "Ofice Desk Organizer".to_string(), // TYPO: "Ofice"
        description: "Keep your office supplies organized.".to_string(),
        price: 24.99,
        category: "demo_typo_issue".to_string(),
    });

    products.push(Product {
        id: "demo_14".to_string(),
        name: "Offce Chair Mat".to_string(), // TYPO: "Offce"
        description: "Protective mat for office chairs on carpet.".to_string(),
        price: 49.99,
        category: "demo_typo_issue".to_string(),
    });

    // Issue #5: Transposition errors (adjacent letter swaps)
    products.push(Product {
        id: "demo_15".to_string(),
        name: "Modern Desk Lamp with LED Light".to_string(),
        description: "Adjustable desk lamp with energy-efficient LED bulbs.".to_string(),
        price: 45.99,
        category: "demo_typo_issue".to_string(),
    });

    products.push(Product {
        id: "demo_16".to_string(),
        name: "Deks Accessories Set".to_string(), // TRANSPOSITION: "Deks"
        description: "Complete set of desk accessories.".to_string(),
        price: 34.99,
        category: "demo_typo_issue".to_string(),
    });

    products.push(Product {
        id: "demo_17".to_string(),
        name: "Lmap Shade Replacement".to_string(), // TRANSPOSITION: "Lmap"
        description: "Replacement lamp shade in various colors.".to_string(),
        price: 19.99,
        category: "demo_typo_issue".to_string(),
    });
}

fn generate_products(count: usize) -> Vec<Product> {
    // Much larger vocabulary for 2M products
    let adjectives = vec![
        "Modern", "Vintage", "Classic", "Contemporary", "Rustic",
        "Industrial", "Minimalist", "Elegant", "Luxurious", "Premium",
        "Deluxe", "Artisan", "Handcrafted", "Designer", "Sleek",
        "Stylish", "Chic", "Sophisticated", "Refined", "Exquisite",
        "Retro", "Mid-Century", "Art Deco", "Victorian", "Colonial",
        "Scandinavian", "Bohemian", "Eclectic", "Farmhouse", "Cottage",
        "Urban", "Coastal", "Tropical", "Zen", "Gothic",
        "Baroque", "Futuristic", "Space-Age", "Brutalist", "Organic",
        "Geometric", "Abstract", "Traditional", "Transitional", "Glam",
        "Shabby Chic", "Country", "French", "Italian", "Japanese",
        "Nordic", "Mediterranean", "Moroccan", "Indian", "Chinese",
    ];

    let materials = vec![
        "Wooden", "Metal", "Glass", "Ceramic", "Marble",
        "Brass", "Copper", "Steel", "Bamboo", "Leather",
        "Oak", "Walnut", "Teak", "Mahogany", "Pine",
        "Maple", "Cherry", "Birch", "Ash", "Acacia",
        "Rattan", "Wicker", "Velvet", "Linen", "Cotton",
        "Wool", "Silk", "Acrylic", "Resin", "Concrete",
        "Stone", "Granite", "Quartz", "Aluminum", "Bronze",
        "Iron", "Wrought Iron", "Stainless Steel", "Plastic", "Fiberglass",
        "Carbon Fiber", "Titanium", "Zinc", "Pewter", "Crystal",
    ];

    let colors = vec![
        "Black", "White", "Gray", "Beige", "Navy",
        "Gold", "Silver", "Charcoal", "Ivory", "Cream",
        "Taupe", "Brown", "Espresso", "Chocolate", "Tan",
        "Blue", "Red", "Green", "Yellow", "Orange",
        "Purple", "Pink", "Burgundy", "Teal", "Turquoise",
        "Aqua", "Mint", "Sage", "Olive", "Emerald",
        "Sapphire", "Ruby", "Amber", "Pearl", "Onyx",
        "Champagne", "Rose", "Coral", "Lavender", "Mauve",
        "Indigo", "Violet", "Magenta", "Crimson", "Scarlet",
    ];

    let product_types = vec![
        ("Coffee Table", "furniture", 299.0),
        ("Side Table", "furniture", 159.0),
        ("Console Table", "furniture", 349.0),
        ("Dining Table", "furniture", 799.0),
        ("Desk", "furniture", 399.0),
        ("Bookshelf", "furniture", 249.0),
        ("Cabinet", "furniture", 499.0),
        ("Dresser", "furniture", 599.0),
        ("Nightstand", "furniture", 189.0),
        ("TV Stand", "furniture", 279.0),
        ("Bench", "furniture", 229.0),
        ("Ottoman", "furniture", 169.0),
        ("Chair", "furniture", 249.0),
        ("Armchair", "furniture", 349.0),
        ("Recliner", "furniture", 699.0),
        ("Office Chair", "furniture", 299.0),
        ("Bar Stool", "furniture", 129.0),
        ("Dining Chair", "furniture", 179.0),
        ("Sofa", "furniture", 899.0),
        ("Loveseat", "furniture", 699.0),
        ("Sectional", "furniture", 1299.0),
        ("Bed Frame", "furniture", 799.0),
        ("Headboard", "furniture", 349.0),
        ("Wardrobe", "furniture", 899.0),
        ("Chest", "furniture", 399.0),
        ("Lamp", "lighting", 79.0),
        ("Table Lamp", "lighting", 69.0),
        ("Floor Lamp", "lighting", 159.0),
        ("Desk Lamp", "lighting", 59.0),
        ("Chandelier", "lighting", 299.0),
        ("Pendant Light", "lighting", 129.0),
        ("Wall Sconce", "lighting", 89.0),
        ("Ceiling Light", "lighting", 99.0),
        ("Track Lighting", "lighting", 179.0),
        ("String Lights", "lighting", 29.0),
        ("Vase", "decor", 45.0),
        ("Bowl", "decor", 39.0),
        ("Planter", "decor", 49.0),
        ("Picture Frame", "decor", 29.0),
        ("Mirror", "decor", 99.0),
        ("Wall Art", "decor", 79.0),
        ("Canvas Print", "decor", 59.0),
        ("Sculpture", "decor", 129.0),
        ("Figurine", "decor", 35.0),
        ("Clock", "decor", 69.0),
        ("Candle Holder", "decor", 25.0),
        ("Throw Pillow", "decor", 29.0),
        ("Throw Blanket", "decor", 59.0),
        ("Rug", "decor", 199.0),
        ("Curtains", "decor", 89.0),
        ("Tapestry", "decor", 79.0),
        ("Basket", "storage", 29.0),
        ("Storage Box", "storage", 35.0),
        ("Shelf", "storage", 79.0),
        ("Organizer", "office", 25.0),
        ("Magazine Rack", "storage", 49.0),
        ("Wine Rack", "storage", 89.0),
        ("Coat Rack", "storage", 69.0),
        ("Shoe Rack", "storage", 59.0),
        ("Tray", "decor", 39.0),
        ("Coasters", "decor", 19.0),
    ];

    let descriptions = vec![
        "perfect for any room",
        "adds elegance to your space",
        "handcrafted with care",
        "designed for modern living",
        "brings warmth and style",
        "a timeless piece",
        "expertly crafted",
        "made to last",
        "eco-friendly materials",
        "sustainable design",
        "space-saving solution",
        "multi-functional piece",
        "easy to assemble",
        "durable construction",
        "weather-resistant",
        "stain-resistant finish",
        "unique conversation starter",
        "complements any decor",
        "practical and beautiful",
        "limited edition design",
        "award-winning style",
        "inspired by nature",
        "minimalist aesthetic",
        "maximalist statement",
        "versatile design",
        "compact size",
        "oversized comfort",
        "perfect proportions",
        "artisan quality",
        "machine washable",
        "easy to clean",
        "low maintenance",
        "high-end materials",
        "budget-friendly",
        "luxury feel",
        "comfortable seating",
        "ergonomic design",
        "adjustable features",
        "customizable options",
        "one-of-a-kind",
    ];

    let noise_words = vec![
        "Pro", "Plus", "Elite", "Series", "Collection", "Edition",
        "X", "XL", "Max", "Mini", "Micro", "Ultra", "Super",
        "2.0", "3000", "5000", "Deluxe", "Special", "Limited",
        "Signature", "Essential", "Ultimate", "Prime", "Premium",
    ];

    let mut products = Vec::with_capacity(count);

    // Use a simple pseudo-random approach based on index
    for i in 0..count {
        let product_type = &product_types[i % product_types.len()];
        let adjective = adjectives[(i / 37) % adjectives.len()];
        let material = materials[(i / 193) % materials.len()];
        let color = colors[(i / 457) % colors.len()];
        let description = descriptions[i % descriptions.len()];
        let noise = noise_words[(i / 79) % noise_words.len()];

        // More variation in name generation (8 different patterns)
        let name = match i % 8 {
            0 => format!("{} {}", adjective, product_type.0),
            1 => format!("{} {}", material, product_type.0),
            2 => format!("{} {} {}", color, adjective, product_type.0),
            3 => format!("{} {} {}", adjective, material, product_type.0),
            4 => format!("{} {} {} {}", noise, color, adjective, product_type.0),
            5 => format!("{} {} {}", material, color, product_type.0),
            6 => format!("{} {} {} {}", adjective, material, noise, product_type.0),
            _ => format!("{} {} {}", color, material, product_type.0),
        };

        // More varied descriptions
        let description_detail = match (i / 13) % 5 {
            0 => format!("Dimensions: {}\"W x {}\"D x {}\"H",
                        20 + (i % 60), 15 + (i % 40), 10 + (i % 50)),
            1 => format!("Weight capacity: {} lbs", 50 + (i % 300)),
            2 => format!("Available in {} finishes", 2 + (i % 8)),
            3 => format!("Includes {} year warranty", 1 + (i % 5)),
            _ => format!("Ships in {} business days", 1 + (i % 14)),
        };

        let full_description = format!(
            "Beautiful {}, {}. Features high-quality construction and timeless design. {}. SKU: SKU-{:08}",
            name.to_lowercase(),
            description,
            description_detail,
            i + 1000000
        );

        // More realistic price variation
        let base_price = product_type.2;
        let price_variation = ((i % 100) as f64) + ((i / 100) as f64 * 0.5);
        let seasonal_discount = if i % 7 == 0 { 0.85 } else { 1.0 }; // 15% off some items
        let price = (base_price + price_variation) * seasonal_discount;

        // Add some subcategories for more variety
        let subcategory = match (i / 11) % 3 {
            0 => format!("{}_bestseller", product_type.1),
            1 => format!("{}_new", product_type.1),
            _ => product_type.1.to_string(),
        };

        products.push(Product {
            id: format!("{}", i + 1),
            name,
            description: full_description,
            price,
            category: subcategory,
        });
    }

    products
}

const HTML_CONTENT: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Tantivy Query Builder - Interactive Demo</title>
    <style>
        * {
            margin: 0;
            padding: 0;
            box-sizing: border-box;
        }

        body {
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Oxygen, Ubuntu, Cantarell, sans-serif;
            background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
            min-height: 100vh;
            padding: 20px;
        }

        .container {
            max-width: 900px;
            margin: 0 auto;
        }

        .header {
            text-align: center;
            color: white;
            margin-bottom: 40px;
        }

        .header h1 {
            font-size: 2.5em;
            margin-bottom: 10px;
        }

        .header p {
            font-size: 1.1em;
            opacity: 0.9;
        }

        .search-card {
            background: white;
            border-radius: 20px;
            padding: 30px;
            box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
            margin-bottom: 30px;
        }

        .search-box {
            position: relative;
            margin-bottom: 20px;
        }

        .search-box input {
            width: 100%;
            padding: 18px 50px 18px 20px;
            font-size: 18px;
            border: 2px solid #e0e0e0;
            border-radius: 12px;
            outline: none;
            transition: all 0.3s;
        }

        .search-box input:focus {
            border-color: #667eea;
            box-shadow: 0 0 0 3px rgba(102, 126, 234, 0.1);
        }

        .search-icon {
            position: absolute;
            right: 20px;
            top: 50%;
            transform: translateY(-50%);
            font-size: 20px;
            color: #999;
        }

        .filters {
            display: grid;
            grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
            gap: 15px;
            margin-bottom: 20px;
        }

        .filter-group {
            display: flex;
            flex-direction: column;
        }

        .filter-group label {
            font-size: 13px;
            font-weight: 600;
            color: #666;
            margin-bottom: 5px;
        }

        .filter-group input, .filter-group select {
            padding: 10px;
            border: 2px solid #e0e0e0;
            border-radius: 8px;
            font-size: 14px;
            outline: none;
            transition: all 0.3s;
        }

        .filter-group input:focus, .filter-group select:focus {
            border-color: #667eea;
        }

        .stats {
            display: flex;
            justify-content: space-between;
            align-items: center;
            padding: 15px 0;
            border-top: 1px solid #e0e0e0;
            color: #666;
            font-size: 14px;
        }

        .results {
            display: grid;
            gap: 15px;
        }

        .product-card {
            background: white;
            border-radius: 12px;
            padding: 20px;
            box-shadow: 0 2px 8px rgba(0, 0, 0, 0.1);
            transition: all 0.3s;
            cursor: pointer;
            display: grid;
            grid-template-columns: 1fr auto;
            gap: 20px;
            align-items: start;
        }

        .product-card:hover {
            transform: translateY(-2px);
            box-shadow: 0 4px 16px rgba(102, 126, 234, 0.2);
        }

        .product-info {
            flex: 1;
        }

        .product-name {
            font-size: 18px;
            font-weight: 600;
            color: #333;
            margin-bottom: 8px;
        }

        .product-description {
            color: #666;
            font-size: 14px;
            line-height: 1.5;
            margin-bottom: 10px;
        }

        .product-meta {
            display: flex;
            gap: 15px;
            font-size: 13px;
            color: #999;
        }

        .product-meta span {
            display: flex;
            align-items: center;
            gap: 5px;
        }

        .product-price {
            font-size: 24px;
            font-weight: 700;
            color: #667eea;
            text-align: right;
        }

        .badge {
            display: inline-block;
            padding: 4px 12px;
            border-radius: 20px;
            font-size: 12px;
            font-weight: 600;
            background: #f0f0f0;
            color: #666;
            margin-top: 5px;
        }

        .badge.furniture { background: #e3f2fd; color: #1976d2; }
        .badge.lighting { background: #fff3e0; color: #f57c00; }
        .badge.decor { background: #f3e5f5; color: #7b1fa2; }
        .badge.demo_typo_issue { background: #ffebee; color: #c62828; }
        .badge.demo_relevance { background: #fff3e0; color: #e65100; }
        .badge.demo_matching { background: #e8f5e9; color: #2e7d32; }

        .demo-banner {
            margin-top: 15px;
            padding: 12px;
            background: rgba(255, 255, 255, 0.15);
            border-radius: 8px;
            font-size: 14px;
            color: white;
        }

        .demo-query {
            display: inline-block;
            padding: 4px 10px;
            background: rgba(255, 255, 255, 0.2);
            border-radius: 4px;
            cursor: pointer;
            margin: 2px;
            transition: all 0.2s;
        }

        .demo-query:hover {
            background: rgba(255, 255, 255, 0.4);
            transform: translateY(-1px);
        }

        .issue-badge {
            display: inline-block;
            padding: 2px 8px;
            background: #ff5252;
            color: white;
            border-radius: 3px;
            font-size: 11px;
            font-weight: 600;
            margin-left: 8px;
        }

        .exact-match {
            border-left: 3px solid #4caf50;
        }

        .typo-match {
            border-left: 3px solid #ff9800;
        }

        .no-results {
            text-align: center;
            padding: 60px 20px;
            color: #999;
        }

        .no-results-icon {
            font-size: 60px;
            margin-bottom: 20px;
        }

        .loading {
            text-align: center;
            padding: 40px;
            color: #999;
        }

        @keyframes spin {
            to { transform: rotate(360deg); }
        }

        .spinner {
            display: inline-block;
            width: 30px;
            height: 30px;
            border: 3px solid #e0e0e0;
            border-top-color: #667eea;
            border-radius: 50%;
            animation: spin 0.6s linear infinite;
        }
        .bucket-score {
            background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
            color: white;
            padding: 4px 10px;
            border-radius: 12px;
            font-size: 13px;
            font-weight: 600;
        }

        .search-mode-badge {
            background: #f0f0f0;
            color: #666;
            padding: 4px 10px;
            border-radius: 12px;
            font-size: 12px;
            font-weight: 600;
        }

        /* Query Builder Styles */
        .mode-toggle {
            display: flex;
            gap: 10px;
            margin-bottom: 20px;
            padding: 15px;
            background: #f8f9fa;
            border-radius: 12px;
        }

        .mode-button {
            flex: 1;
            padding: 12px 20px;
            border: 2px solid #e0e0e0;
            background: white;
            border-radius: 8px;
            cursor: pointer;
            font-size: 14px;
            font-weight: 600;
            transition: all 0.3s;
        }

        .mode-button:hover {
            border-color: #667eea;
        }

        .mode-button.active {
            background: #667eea;
            border-color: #667eea;
            color: white;
        }

        .query-builder {
            background: #f8f9fa;
            padding: 20px;
            border-radius: 12px;
            margin-bottom: 20px;
        }

        .query-term {
            background: white;
            padding: 15px;
            border-radius: 8px;
            margin-bottom: 10px;
            border: 2px solid #e0e0e0;
        }

        .term-header {
            display: flex;
            gap: 10px;
            align-items: center;
            margin-bottom: 10px;
        }

        .operator-select {
            padding: 8px 12px;
            border: 2px solid #e0e0e0;
            border-radius: 6px;
            font-size: 13px;
            font-weight: 700;
            background: white;
            min-width: 80px;
        }

        .operator-select.and { color: #2e7d32; border-color: #4caf50; }
        .operator-select.or { color: #1976d2; border-color: #2196f3; }
        .operator-select.not { color: #c62828; border-color: #f44336; }

        .term-input {
            flex: 1;
            padding: 10px;
            border: 2px solid #e0e0e0;
            border-radius: 6px;
            font-size: 14px;
        }

        .remove-term {
            padding: 8px 12px;
            background: #ff5252;
            color: white;
            border: none;
            border-radius: 6px;
            cursor: pointer;
            font-weight: 600;
        }

        .remove-term:hover {
            background: #ff1744;
        }

        .term-options {
            display: grid;
            grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
            gap: 10px;
        }

        .option-group {
            display: flex;
            flex-direction: column;
            gap: 5px;
        }

        .option-group label {
            font-size: 12px;
            font-weight: 600;
            color: #666;
        }

        .checkbox-group {
            display: flex;
            gap: 15px;
            align-items: center;
        }

        .checkbox-group label {
            display: flex;
            align-items: center;
            gap: 5px;
            font-size: 13px;
            cursor: pointer;
        }

        .add-term-btn {
            width: 100%;
            padding: 12px;
            background: #667eea;
            color: white;
            border: none;
            border-radius: 8px;
            font-size: 14px;
            font-weight: 600;
            cursor: pointer;
            transition: all 0.3s;
        }

        .add-term-btn:hover {
            background: #5568d3;
        }

        .feature-table {
            background: white;
            border-radius: 12px;
            padding: 20px;
            margin-bottom: 20px;
        }

        .feature-table h3 {
            margin-bottom: 15px;
            color: #333;
        }

        .feature-table table {
            width: 100%;
            border-collapse: collapse;
        }

        .feature-table th,
        .feature-table td {
            padding: 12px;
            text-align: left;
            border-bottom: 1px solid #e0e0e0;
        }

        .feature-table th {
            background: #f8f9fa;
            font-weight: 600;
            color: #666;
        }

        .support-yes {
            color: #2e7d32;
            font-weight: 700;
        }

        .support-no {
            color: #c62828;
            font-weight: 700;
        }

        .support-partial {
            color: #f57c00;
            font-weight: 700;
        }

        .query-preview {
            background: #263238;
            color: #aed581;
            padding: 15px;
            border-radius: 8px;
            font-family: 'Courier New', monospace;
            font-size: 13px;
            margin-top: 15px;
            overflow-x: auto;
        }

        .query-preview-label {
            color: #90caf9;
            font-size: 11px;
            font-weight: 600;
            margin-bottom: 5px;
        }

        .compatibility-warning {
            background: #fff3e0;
            border-left: 4px solid #ff9800;
            padding: 12px;
            border-radius: 6px;
            margin-top: 15px;
            font-size: 13px;
            color: #e65100;
        }

        .compatibility-warning.error {
            background: #ffebee;
            border-left-color: #f44336;
            color: #c62828;
        }

        .compatibility-warning.success {
            background: #e8f5e9;
            border-left-color: #4caf50;
            color: #2e7d32;
        }

        .collapsible {
            cursor: pointer;
            user-select: none;
        }

        .collapsible:hover {
            opacity: 0.8;
        }

        .collapsed {
            display: none;
        }
    </style>
</head>
<body>
    <div class="container">
        <div class="header">
            <h1>🔧 Tantivy Query Builder</h1>
            <p>Visual demonstration of all Tantivy features - <strong>2 MILLION</strong> products indexed</p>
        </div>

        <!-- Feature Comparison Table -->
        <div class="feature-table">
            <h3 class="collapsible" onclick="toggleSection('featureTableBody')">📊 Tantivy Features Comparison ▼</h3>
            <div id="featureTableBody">
                <table>
                    <thead>
                        <tr>
                            <th>Feature</th>
                            <th>Traditional Search</th>
                            <th>Bucket Sort</th>
                            <th>Description</th>
                        </tr>
                    </thead>
                    <tbody>
                        <tr>
                            <td><strong>Boolean AND/OR/NOT</strong></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td><span class="support-no">❌ Not Supported</span></td>
                            <td>Combine queries with boolean logic</td>
                        </tr>
                        <tr>
                            <td><strong>Phrase Query</strong></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td><span class="support-no">❌ Not Supported</span></td>
                            <td>Match exact phrases (e.g., "wireless headphones")</td>
                        </tr>
                        <tr>
                            <td><strong>Multi-field Search</strong></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td><span class="support-no">❌ Single Field Only</span></td>
                            <td>Search across multiple fields simultaneously</td>
                        </tr>
                        <tr>
                            <td><strong>Range Queries</strong></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td><span class="support-partial">⚠️ Pre-filter Only</span></td>
                            <td>Filter by numeric/date ranges</td>
                        </tr>
                        <tr>
                            <td><strong>Fuzzy Matching</strong></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td>Tolerate typos (1-2 character edits)</td>
                        </tr>
                        <tr>
                            <td><strong>Typo-Aware Ranking</strong></td>
                            <td><span class="support-no">❌ Issue #563</span></td>
                            <td><span class="support-yes">✅ Core Feature</span></td>
                            <td>Exact matches always rank before typos</td>
                        </tr>
                        <tr>
                            <td><strong>BM25 Scoring</strong></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td><span class="support-no">❌ Not Used</span></td>
                            <td>Statistical relevance scoring</td>
                        </tr>
                        <tr>
                            <td><strong>Filter Integration</strong></td>
                            <td><span class="support-yes">✅ Full Support</span></td>
                            <td><span class="support-partial">⚠️ Pre-filter Only</span></td>
                            <td>Combine filters with text search</td>
                        </tr>
                    </tbody>
                </table>
            </div>
        </div>

        <!-- Search Mode Toggle -->
        <div class="search-card">
            <div class="mode-toggle">
                <button class="mode-button active" id="simpleMode" onclick="setSearchUI('simple')">
                    🔎 Simple Search
                </button>
                <button class="mode-button" id="advancedMode" onclick="setSearchUI('advanced')">
                    🔧 Advanced Query Builder
                </button>
            </div>

            <!-- Simple Search UI -->
            <div id="simpleSearchUI">
                <div class="search-box">
                    <input
                        type="text"
                        id="searchInput"
                        placeholder="Search for products... (e.g., modern lamp, wooden chair)"
                        autocomplete="off"
                    >
                    <span class="search-icon">🔍</span>
                </div>

                <div class="filters">
                    <div class="filter-group">
                        <label>Min Price ($)</label>
                        <input type="number" id="minPrice" placeholder="0" min="0" step="10">
                    </div>
                    <div class="filter-group">
                        <label>Max Price ($)</label>
                        <input type="number" id="maxPrice" placeholder="Any" min="0" step="10">
                    </div>
                    <div class="filter-group">
                        <label>Search Mode 🎯</label>
                        <select id="searchMode">
                            <option value="traditional">🔎 Traditional (BM25)</option>
                            <option value="bucket">✨ Bucket Sort (Typo-Aware)</option>
                        </select>
                    </div>
                    <div class="filter-group">
                        <label>Category</label>
                        <select id="category">
                            <option value="">All Categories</option>
                            <option value="furniture">Furniture</option>
                            <option value="lighting">Lighting</option>
                            <option value="decor">Decor</option>
                            <option value="storage">Storage</option>
                            <option value="office">Office</option>
                        </select>
                    </div>
                </div>
            </div>

            <!-- Advanced Query Builder UI -->
            <div id="advancedSearchUI" style="display: none;">
                <div class="query-builder" id="queryBuilder">
                    <div id="queryTerms"></div>
                    <button class="add-term-btn" onclick="addQueryTerm()">➕ Add Query Term</button>
                </div>

                <div class="filters">
                    <div class="filter-group">
                        <label>Min Price ($)</label>
                        <input type="number" id="advMinPrice" placeholder="0" min="0" step="10">
                    </div>
                    <div class="filter-group">
                        <label>Max Price ($)</label>
                        <input type="number" id="advMaxPrice" placeholder="Any" min="0" step="10">
                    </div>
                    <div class="filter-group">
                        <label>Search Mode 🎯</label>
                        <select id="advSearchMode">
                            <option value="traditional">🔎 Traditional (BM25)</option>
                            <option value="bucket">✨ Bucket Sort (Typo-Aware)</option>
                        </select>
                    </div>
                    <div class="filter-group">
                        <label>Category</label>
                        <select id="advCategory">
                            <option value="">All Categories</option>
                            <option value="furniture">Furniture</option>
                            <option value="lighting">Lighting</option>
                            <option value="decor">Decor</option>
                            <option value="storage">Storage</option>
                            <option value="office">Office</option>
                        </select>
                    </div>
                </div>

                <button class="add-term-btn" onclick="performAdvancedSearch()" style="margin-top: 15px;">
                    🔍 Execute Query
                </button>

                <div class="query-preview">
                    <div class="query-preview-label">QUERY PREVIEW:</div>
                    <div id="queryPreview">No query terms added yet</div>
                </div>

                <div id="compatibilityWarning"></div>
            </div>

            <div class="stats" id="stats" style="display: none;">
                <span id="resultCount">0 results</span>
                <span id="searchTime"></span>
            </div>
        </div>

        <div class="results" id="results"></div>
    </div>

    <script>
        // State
        let queryTerms = [];
        let termCounter = 0;
        let currentUI = 'simple';

        // Simple Search Elements
        const searchInput = document.getElementById('searchInput');
        const minPrice = document.getElementById('minPrice');
        const maxPrice = document.getElementById('maxPrice');
        const category = document.getElementById('category');
        const results = document.getElementById('results');
        const stats = document.getElementById('stats');
        const resultCount = document.getElementById('resultCount');
        const searchTime = document.getElementById('searchTime');

        let searchTimeout;

        // Initialize
        searchInput.addEventListener('input', debounceSearch);
        minPrice.addEventListener('input', debounceSearch);
        maxPrice.addEventListener('input', debounceSearch);
        category.addEventListener('change', performSearch);
        document.getElementById('searchMode').addEventListener('change', performSearch);
        searchInput.focus();

        // UI Toggle
        function setSearchUI(mode) {
            currentUI = mode;
            document.getElementById('simpleMode').classList.toggle('active', mode === 'simple');
            document.getElementById('advancedMode').classList.toggle('active', mode === 'advanced');
            document.getElementById('simpleSearchUI').style.display = mode === 'simple' ? 'block' : 'none';
            document.getElementById('advancedSearchUI').style.display = mode === 'advanced' ? 'block' : 'none';

            if (mode === 'advanced' && queryTerms.length === 0) {
                addQueryTerm();
            }
        }

        function toggleSection(id) {
            const element = document.getElementById(id);
            element.classList.toggle('collapsed');
        }

        // Query Builder Functions
        function addQueryTerm() {
            const id = termCounter++;
            const term = {
                id: id,
                text: '',
                fields: ['name', 'description'],
                operator: queryTerms.length === 0 ? 'AND' : 'OR',
                is_phrase: false,
                fuzzy: true,
                fuzzy_distance: 2
            };
            queryTerms.push(term);
            renderQueryTerms();
            updateQueryPreview();
        }

        function removeQueryTerm(id) {
            queryTerms = queryTerms.filter(t => t.id !== id);
            renderQueryTerms();
            updateQueryPreview();
        }

        function updateQueryTerm(id, field, value) {
            const term = queryTerms.find(t => t.id === id);
            if (term) {
                if (field === 'fields') {
                    const checkbox = event.target;
                    if (checkbox.checked) {
                        if (!term.fields.includes(value)) term.fields.push(value);
                    } else {
                        term.fields = term.fields.filter(f => f !== value);
                    }
                } else {
                    term[field] = value;
                }
                updateQueryPreview();
            }
        }

        function renderQueryTerms() {
            const container = document.getElementById('queryTerms');
            container.innerHTML = queryTerms.map(term => `
                <div class="query-term">
                    <div class="term-header">
                        ${term !== queryTerms[0] ? `
                            <select class="operator-select ${term.operator.toLowerCase()}"
                                    onchange="updateQueryTerm(${term.id}, 'operator', this.value); this.className = 'operator-select ' + this.value.toLowerCase();">
                                <option value="AND" ${term.operator === 'AND' ? 'selected' : ''}>AND</option>
                                <option value="OR" ${term.operator === 'OR' ? 'selected' : ''}>OR</option>
                                <option value="NOT" ${term.operator === 'NOT' ? 'selected' : ''}>NOT</option>
                            </select>
                        ` : '<div style="width: 80px; text-align: center; font-weight: 700; color: #666;">SEARCH</div>'}
                        <input type="text" class="term-input"
                               placeholder="Enter search term..."
                               value="${term.text}"
                               oninput="updateQueryTerm(${term.id}, 'text', this.value)">
                        <button class="remove-term" onclick="removeQueryTerm(${term.id})">✕</button>
                    </div>
                    <div class="term-options">
                        <div class="option-group">
                            <label>Search Fields</label>
                            <div class="checkbox-group">
                                <label>
                                    <input type="checkbox" ${term.fields.includes('name') ? 'checked' : ''}
                                           onchange="updateQueryTerm(${term.id}, 'fields', 'name')">
                                    Name
                                </label>
                                <label>
                                    <input type="checkbox" ${term.fields.includes('description') ? 'checked' : ''}
                                           onchange="updateQueryTerm(${term.id}, 'fields', 'description')">
                                    Description
                                </label>
                            </div>
                        </div>
                        <div class="option-group">
                            <label>Query Options</label>
                            <div class="checkbox-group">
                                <label>
                                    <input type="checkbox" ${term.is_phrase ? 'checked' : ''}
                                           onchange="updateQueryTerm(${term.id}, 'is_phrase', this.checked)">
                                    Phrase Query
                                </label>
                                <label>
                                    <input type="checkbox" ${term.fuzzy ? 'checked' : ''}
                                           onchange="updateQueryTerm(${term.id}, 'fuzzy', this.checked)">
                                    Fuzzy Match
                                </label>
                            </div>
                        </div>
                        ${term.fuzzy ? `
                            <div class="option-group">
                                <label>Fuzzy Distance</label>
                                <select onchange="updateQueryTerm(${term.id}, 'fuzzy_distance', parseInt(this.value))">
                                    <option value="1" ${term.fuzzy_distance === 1 ? 'selected' : ''}>1 edit</option>
                                    <option value="2" ${term.fuzzy_distance === 2 ? 'selected' : ''}>2 edits</option>
                                </select>
                            </div>
                        ` : ''}
                    </div>
                </div>
            `).join('');
        }

        function updateQueryPreview() {
            const mode = document.getElementById('advSearchMode').value;
            let preview = '';
            let warnings = [];

            if (queryTerms.length === 0) {
                preview = 'No query terms added yet';
            } else {
                const queryParts = queryTerms.map((term, idx) => {
                    if (!term.text) return null;

                    let part = '';
                    if (idx > 0) part += `<span style="color: #ff9800;">${term.operator}</span> `;

                    const fields = term.fields.length > 0 ? term.fields.join(', ') : 'none';
                    part += `<span style="color: #90caf9;">${fields}:</span>`;

                    if (term.is_phrase) {
                        part += `<span style="color: #ffeb3b;">"${term.text}"</span>`;
                        if (mode === 'bucket') warnings.push('Phrase queries not supported in bucket sort');
                    } else if (term.fuzzy) {
                        part += `<span style="color: #aed581;">${term.text}~${term.fuzzy_distance}</span>`;
                    } else {
                        part += `<span style="color: #aed581;">${term.text}</span>`;
                    }

                    return part;
                }).filter(p => p !== null);

                preview = queryParts.join('<br>');
            }

            // Check for compatibility issues
            if (mode === 'bucket') {
                const hasMultipleTerms = queryTerms.filter(t => t.text).length > 1;
                const hasMultiFields = queryTerms.some(t => t.fields.length > 1);
                const hasPhrase = queryTerms.some(t => t.is_phrase);
                const hasNot = queryTerms.some(t => t.operator === 'NOT');

                if (hasMultipleTerms) warnings.push('Bucket sort has limited multi-term support');
                if (hasMultiFields) warnings.push('Bucket sort only searches one field at a time');
                if (hasPhrase) warnings.push('Phrase queries not supported in bucket sort');
                if (hasNot) warnings.push('NOT operator not supported in bucket sort');
            }

            document.getElementById('queryPreview').innerHTML = preview;

            const warningDiv = document.getElementById('compatibilityWarning');
            if (warnings.length > 0) {
                warningDiv.innerHTML = `<div class="compatibility-warning error">
                    <strong>⚠️ Compatibility Issues:</strong><br>
                    ${warnings.map(w => `• ${w}`).join('<br>')}
                </div>`;
            } else if (queryTerms.some(t => t.text)) {
                warningDiv.innerHTML = `<div class="compatibility-warning success">
                    <strong>✅ Query is compatible with ${mode} search</strong>
                </div>`;
            } else {
                warningDiv.innerHTML = '';
            }
        }

        async function performAdvancedSearch() {
            const mode = document.getElementById('advSearchMode').value;
            const min = document.getElementById('advMinPrice').value;
            const max = document.getElementById('advMaxPrice').value;
            const cat = document.getElementById('advCategory').value;

            const validTerms = queryTerms.filter(t => t.text.trim() !== '');

            if (validTerms.length === 0 && !min && !max && !cat) {
                results.innerHTML = '';
                stats.style.display = 'none';
                return;
            }

            results.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
            stats.style.display = 'flex';

            const request = {
                terms: validTerms.map(t => ({
                    text: t.text,
                    fields: t.fields,
                    operator: t.operator,
                    is_phrase: t.is_phrase,
                    fuzzy: t.fuzzy,
                    fuzzy_distance: t.fuzzy_distance
                })),
                min_price: min ? parseFloat(min) : null,
                max_price: max ? parseFloat(max) : null,
                category: cat || null,
                mode: mode
            };

            const startTime = performance.now();

            try {
                const response = await fetch('/api/advanced-search', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify(request)
                });
                const data = await response.json();
                const endTime = performance.now();
                const duration = (endTime - startTime).toFixed(0);

                displayResults(data, duration);
            } catch (error) {
                results.innerHTML = '<div class="no-results"><div class="no-results-icon">❌</div><p>Error loading results</p></div>';
            }
        }

        // Simple Search Functions
        function debounceSearch() {
            clearTimeout(searchTimeout);
            searchTimeout = setTimeout(performSearch, 150);
        }

        async function performSearch() {
            const query = searchInput.value.trim();
            const min = minPrice.value;
            const max = maxPrice.value;
            const cat = category.value;

            console.log('performSearch called:', { query, min, max, cat });

            if (query || min || max || cat) {
                results.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
                stats.style.display = 'flex';
            } else {
                results.innerHTML = '';
                stats.style.display = 'none';
                return;
            }

            const mode = document.getElementById('searchMode').value;
            const params = new URLSearchParams();
            if (query) params.append('q', query);
            if (min) params.append('min_price', min);
            if (max) params.append('max_price', max);
            if (cat) params.append('category', cat);
            if (mode) params.append('mode', mode);

            const url = `/api/search?${params}`;
            console.log('Fetching:', url);

            const startTime = performance.now();

            try {
                const response = await fetch(url);
                console.log('Response status:', response.status);
                const data = await response.json();
                console.log('Data received:', data.length, 'results');
                const endTime = performance.now();
                const duration = (endTime - startTime).toFixed(0);

                displayResults(data, duration);
            } catch (error) {
                console.error('Search error:', error);
                results.innerHTML = '<div class="no-results"><div class="no-results-icon">❌</div><p>Error: ' + error.message + '</p></div>';
            }
        }

        function displayResults(data, duration) {
            if (data.length === 0) {
                results.innerHTML = `
                    <div class="no-results">
                        <div class="no-results-icon">🔍</div>
                        <p><strong>No products found</strong></p>
                        <p>Try different keywords or adjust your filters</p>
                    </div>
                `;
                resultCount.textContent = '0 results';
                searchTime.textContent = `${duration}ms`;
                return;
            }

            resultCount.textContent = `${data.length} result${data.length !== 1 ? 's' : ''}`;
            searchTime.textContent = `⚡ ${duration}ms`;

            results.innerHTML = data.map(product => {
                const hasTypo = product.name.toLowerCase().match(/(blutooth|bluetoth|bluethooth|labtop|ofice|offce|deks|lmap)/);
                const cardClass = hasTypo ? 'product-card typo-match' : 'product-card exact-match';
                const issueLabel = hasTypo ? '<span class="issue-badge">TYPO IN NAME</span>' : '';

                return `
                <div class="${cardClass}">
                    <div class="product-info">
                        <div class="product-name">
                            ${escapeHtml(product.name)}
                            ${issueLabel}
                        </div>
                        <div class="product-description">${escapeHtml(product.description)}</div>
                        <div class="product-meta">
                            <span class="badge ${product.category}">${product.category.replace(/_/g, ' ')}</span>
                            ${product.score_details ?
                                `<span class="bucket-score">🎯 ${product.score_details}</span>` :
                                `<span>Score: ${product.score.toFixed(2)}</span>`
                            }
                            <span class="search-mode-badge">${product.search_mode === 'bucket' ? '✨ Bucket' : '🔎 Traditional'}</span>
                        </div>
                    </div>
                    <div class="product-price">
                        $${product.price.toFixed(2)}
                    </div>
                </div>
            `}).join('');
        }

        function escapeHtml(text) {
            const div = document.createElement('div');
            div.textContent = text;
            return div.innerHTML;
        }
    </script>
</body>
</html>
"#;
