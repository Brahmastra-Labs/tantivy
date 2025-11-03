#!/bin/bash
# Launch the Product Search Web UI
cd "$(dirname "$0")"
echo "🚀 Starting Product Search Web UI..."
echo ""
cargo run --release --example product_search_web
