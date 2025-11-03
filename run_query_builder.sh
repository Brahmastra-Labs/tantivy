#!/bin/bash

echo "🔧 Starting Tantivy Query Builder Demo..."
echo ""
echo "This will start a web server on http://localhost:3000"
echo "The demo includes:"
echo "  • Visual query builder for all Tantivy features"
echo "  • Feature comparison table (Traditional vs Bucket Sort)"
echo "  • Real-time compatibility warnings"
echo "  • 2 million product dataset"
echo ""
echo "Features you can test:"
echo "  ✅ Boolean queries (AND/OR/NOT)"
echo "  ✅ Phrase queries"
echo "  ✅ Multi-field search"
echo "  ✅ Range queries (price filters)"
echo "  ✅ Fuzzy matching with adjustable distance"
echo "  ⚠️  Compare Traditional vs Bucket Sort modes"
echo ""
echo "Press Ctrl+C to stop the server"
echo ""

cargo run --release --example product_search_web
