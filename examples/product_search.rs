// # Product Search Example
//
// This example demonstrates a practical product search engine similar to
// an e-commerce product search interface. It includes:
// - Fuzzy text search across product names and descriptions
// - Price range filtering
// - Category filtering
// - Large dataset (10,000 products) for realistic performance testing
//
// This is inspired by a Flutter product search implementation and shows how
// Tantivy can be used for real-world search scenarios.

use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::ops::Bound;
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, FuzzyTermQuery, Occur, Query, RangeQuery, TermQuery};
use tantivy::schema::*;
use tantivy::{doc, Index, IndexWriter, ReloadPolicy, Term};
use tempfile::TempDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Product {
    id: String,
    name: String,
    description: String,
    price: f64, // in dollars
    category: String,
}

fn main() -> tantivy::Result<()> {
    println!("🔍 Product Search Engine - Powered by Tantivy\n");
    println!("Initializing search engine...");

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
    println!("📦 Generating 10,000 products...");
    let products = generate_products(10000);

    let index_start = std::time::Instant::now();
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
    let index_duration = index_start.elapsed();

    println!("✅ Indexed {} products in {:?}", products.len(), index_duration);
    println!("   Average: {:.2}ms per product\n", index_duration.as_millis() as f64 / products.len() as f64);

    // Create reader and searcher
    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::OnCommitWithDelay)
        .try_into()?;

    println!("═══════════════════════════════════════════════════════════");
    println!("🔍 Interactive Product Search");
    println!("═══════════════════════════════════════════════════════════");
    println!();
    println!("💡 Search Tips:");
    println!("   • Type any product name or description");
    println!("   • Add filters: min_price:100 max_price:500 category:furniture");
    println!("   • Fuzzy matching: 'tabel' finds 'table', 'lamp' finds 'lamps'");
    println!("   • Categories: furniture, lighting, decor");
    println!();
    println!("📝 Example searches:");
    println!("   modern lamp");
    println!("   wooden max_price:300");
    println!("   chair category:furniture min_price:200");
    println!();
    println!("Type 'help' for more info, 'quit' to exit");
    println!("═══════════════════════════════════════════════════════════\n");

    loop {
        print!("🔍 Search > ");
        io::stdout().flush()?;

        let mut input = String::new();
        io::stdin().read_line(&mut input)?;
        let input = input.trim();

        if input.is_empty() {
            continue;
        }

        // Handle special commands
        if input == "quit" || input == "exit" || input == "q" {
            println!("\n👋 Thanks for using Tantivy Product Search!");
            break;
        }

        if input == "help" || input == "h" || input == "?" {
            print_help();
            continue;
        }

        if input == "clear" || input == "cls" {
            print!("\x1B[2J\x1B[1;1H"); // Clear screen
            continue;
        }

        // Parse input
        let parts: Vec<&str> = input.split_whitespace().collect();
        let mut query_terms = Vec::new();
        let mut min_price = None;
        let mut max_price = None;
        let mut category_filter = None;

        for part in parts {
            if part.starts_with("min_price:") || part.starts_with("min:") {
                let price_str = part.strip_prefix("min_price:").or_else(|| part.strip_prefix("min:"));
                min_price = price_str.and_then(|s| s.parse().ok());
            } else if part.starts_with("max_price:") || part.starts_with("max:") {
                let price_str = part.strip_prefix("max_price:").or_else(|| part.strip_prefix("max:"));
                max_price = price_str.and_then(|s| s.parse().ok());
            } else if part.starts_with("category:") || part.starts_with("cat:") {
                category_filter = part.strip_prefix("category:").or_else(|| part.strip_prefix("cat:"));
            } else {
                query_terms.push(part);
            }
        }

        let query = query_terms.join(" ");
        if query.is_empty() && min_price.is_none() && max_price.is_none() && category_filter.is_none() {
            println!("❌ Please enter a search query or filter\n");
            continue;
        }

        let search_query = if query.is_empty() { "*" } else { &query };

        println!();
        match search_products(&reader, &schema, name, search_query, min_price, max_price, category_filter) {
            Ok(_) => {},
            Err(e) => println!("❌ Error: {}\n", e),
        }
    }

    Ok(())
}

fn print_help() {
    println!();
    println!("╔═══════════════════════════════════════════════════════════╗");
    println!("║           🔍 Product Search Help                          ║");
    println!("╚═══════════════════════════════════════════════════════════╝");
    println!();
    println!("📝 BASIC SEARCH:");
    println!("   Just type what you're looking for:");
    println!("   > lamp");
    println!("   > wooden chair");
    println!("   > modern desk");
    println!();
    println!("💰 PRICE FILTERS:");
    println!("   min:X or min_price:X    Set minimum price");
    println!("   max:X or max_price:X    Set maximum price");
    println!("   Examples:");
    println!("   > lamp max:100");
    println!("   > sofa min:500 max:1000");
    println!();
    println!("📂 CATEGORY FILTERS:");
    println!("   cat:X or category:X     Filter by category");
    println!("   Available: furniture, lighting, decor");
    println!("   Examples:");
    println!("   > modern cat:furniture");
    println!("   > elegant category:lighting");
    println!();
    println!("🔥 COMBINED SEARCH:");
    println!("   Mix text search with filters:");
    println!("   > wooden chair min:200 max:400 cat:furniture");
    println!("   > elegant lamp max:150 category:lighting");
    println!();
    println!("✨ FUZZY MATCHING:");
    println!("   Typos are automatically handled:");
    println!("   'tabel' finds 'table', 'cahir' finds 'chair'");
    println!();
    println!("⌨️  COMMANDS:");
    println!("   help, h, ?      Show this help message");
    println!("   clear, cls      Clear the screen");
    println!("   quit, exit, q   Exit the program");
    println!();
    println!("═══════════════════════════════════════════════════════════\n");
}

fn search_products(
    reader: &tantivy::IndexReader,
    schema: &Schema,
    _default_field: Field,
    query_str: &str,
    min_price: Option<f64>,
    max_price: Option<f64>,
    category_filter: Option<&str>,
) -> tantivy::Result<()> {
    let searcher = reader.searcher();
    let name_field = schema.get_field("name").unwrap();
    let description_field = schema.get_field("description").unwrap();
    let price_field = schema.get_field("price").unwrap();
    let category_field = schema.get_field("category").unwrap();

    let search_start = std::time::Instant::now();

    // Build query
    let mut subqueries: Vec<(Occur, Box<dyn Query>)> = Vec::new();

    // Add fuzzy term queries for each word in the search query
    for term_str in query_str.split_whitespace() {
        // Search in name field
        let name_term = Term::from_field_text(name_field, term_str);
        let name_query = FuzzyTermQuery::new(name_term, 2, true);

        // Search in description field
        let desc_term = Term::from_field_text(description_field, term_str);
        let desc_query = FuzzyTermQuery::new(desc_term, 2, true);

        // Combine with OR (at least one should match)
        let text_query = BooleanQuery::new(vec![
            (Occur::Should, Box::new(name_query) as Box<dyn Query>),
            (Occur::Should, Box::new(desc_query) as Box<dyn Query>),
        ]);

        subqueries.push((Occur::Must, Box::new(text_query)));
    }

    // Add price range filter if specified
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

    // Add category filter if specified
    if let Some(cat) = category_filter {
        let category_term = Term::from_field_text(category_field, cat);
        let category_query = TermQuery::new(category_term, IndexRecordOption::Basic);
        subqueries.push((Occur::Must, Box::new(category_query)));
    }

    let final_query = BooleanQuery::new(subqueries);

    // Execute search
    let top_docs = searcher.search(&final_query, &TopDocs::with_limit(10))?;

    let search_duration = search_start.elapsed();

    if top_docs.is_empty() {
        println!("❌ No products found");
        println!("⏱️  Search took: {:?}\n", search_duration);
        return Ok(());
    }

    println!("✅ Found {} results (showing top {})", top_docs.len().min(10), top_docs.len());
    println!("⏱️  Search took: {:?}\n", search_duration);

    // Display results
    for (rank, (score, doc_address)) in top_docs.iter().enumerate() {
        let retrieved_doc: TantivyDocument = searcher.doc(*doc_address)?;

        let product_name = retrieved_doc
            .get_first(name_field)
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown");

        let product_price = retrieved_doc
            .get_first(price_field)
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);

        let product_category = retrieved_doc
            .get_first(category_field)
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown");

        let product_desc = retrieved_doc
            .get_first(description_field)
            .and_then(|v| v.as_str())
            .unwrap_or("");

        println!("{}. {} (Score: {:.2})", rank + 1, product_name, score);
        println!("   💰 ${:.2} | 📂 {}", product_price, product_category);
        if !product_desc.is_empty() {
            let short_desc = if product_desc.len() > 80 {
                format!("{}...", &product_desc[..80])
            } else {
                product_desc.to_string()
            };
            println!("   📝 {}", short_desc);
        }
        println!();
    }

    Ok(())
}

fn generate_products(count: usize) -> Vec<Product> {
    let adjectives = vec![
        "Modern", "Vintage", "Classic", "Contemporary", "Rustic",
        "Industrial", "Minimalist", "Elegant", "Luxurious", "Premium",
        "Deluxe", "Artisan", "Handcrafted", "Designer", "Sleek",
        "Stylish", "Chic", "Sophisticated", "Refined", "Exquisite",
    ];

    let materials = vec![
        "Wooden", "Metal", "Glass", "Ceramic", "Marble",
        "Brass", "Copper", "Steel", "Bamboo", "Leather",
        "Oak", "Walnut", "Teak", "Mahogany",
    ];

    let colors = vec![
        "Black", "White", "Gray", "Beige", "Navy",
        "Gold", "Silver", "Charcoal", "Ivory",
    ];

    let product_types = vec![
        ("Coffee Table", "furniture", 299.0),
        ("Side Table", "furniture", 159.0),
        ("Dining Table", "furniture", 799.0),
        ("Desk", "furniture", 399.0),
        ("Bookshelf", "furniture", 249.0),
        ("Chair", "furniture", 249.0),
        ("Sofa", "furniture", 899.0),
        ("Lamp", "lighting", 79.0),
        ("Chandelier", "lighting", 299.0),
        ("Floor Lamp", "lighting", 159.0),
        ("Pendant Light", "lighting", 129.0),
        ("Vase", "decor", 45.0),
        ("Mirror", "decor", 99.0),
        ("Clock", "decor", 69.0),
        ("Rug", "decor", 199.0),
        ("Sculpture", "decor", 129.0),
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
    ];

    let mut products = Vec::with_capacity(count);

    for i in 0..count {
        let product_type = &product_types[i % product_types.len()];
        let adjective = adjectives[(i / 40) % adjectives.len()];
        let material = materials[(i / 250) % materials.len()];
        let color = colors[(i / 417) % colors.len()];
        let description = descriptions[i % descriptions.len()];

        // Vary the name format
        let name = match i % 4 {
            0 => format!("{} {}", adjective, product_type.0),
            1 => format!("{} {}", material, product_type.0),
            2 => format!("{} {} {}", color, adjective, product_type.0),
            _ => format!("{} {} {}", adjective, material, product_type.0),
        };

        let full_description = format!(
            "Beautiful {}, {}. Features high-quality construction and timeless design.",
            name.to_lowercase(),
            description
        );

        // Vary prices
        let base_price = product_type.2;
        let price_variation = ((i % 100) as f64) + ((i / 100) as f64 * 0.5);
        let price = base_price + price_variation;

        products.push(Product {
            id: format!("{}", i + 1),
            name,
            description: full_description,
            price,
            category: product_type.1.to_string(),
        });
    }

    products
}
