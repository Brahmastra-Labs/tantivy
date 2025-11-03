use crate::schema::{Field, Term};

/// A graph representation of the user's query.
///
/// Nodes represent query terms (or phrases), edges represent
/// valid sequences of terms. For now, we keep this simple:
/// START -> Term1 -> Term2 -> ... -> END
///
/// This can be extended later to support:
/// - Synonyms (multiple paths for same position)
/// - Phrases (multi-word nodes)
/// - Optional terms (paths that skip nodes)
#[derive(Debug, Clone)]
pub struct QueryGraph {
    /// Query terms in order
    pub terms: Vec<LocatedQueryTerm>,
    /// The field being searched
    pub field: Field,
}

/// A query term with its position in the original query
#[derive(Debug, Clone)]
pub struct LocatedQueryTerm {
    /// The term to search for
    pub term: Term,
    /// Position in original query (0-indexed)
    pub position: u16,
}

impl QueryGraph {
    /// Build a simple query graph from a query string.
    ///
    /// For now, this just tokenizes the string and creates a linear graph.
    /// Each word becomes a term node.
    pub fn from_query_string(query: &str, field: Field) -> Self {
        let terms: Vec<LocatedQueryTerm> = query
            .split_whitespace()
            .enumerate()
            .map(|(pos, word)| LocatedQueryTerm {
                term: Term::from_field_text(field, word),
                position: pos as u16,
            })
            .collect();

        QueryGraph { terms, field }
    }

    /// Get all terms in this query
    pub fn all_terms(&self) -> &[LocatedQueryTerm] {
        &self.terms
    }

    /// Number of terms in query
    pub fn term_count(&self) -> usize {
        self.terms.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Schema, TEXT};

    #[test]
    fn test_query_graph_from_string() {
        let mut schema_builder = Schema::builder();
        let field = schema_builder.add_text_field("title", TEXT);
        let _schema = schema_builder.build();

        let query = QueryGraph::from_query_string("wireless bluetooth headphones", field);

        assert_eq!(query.term_count(), 3);
        assert_eq!(query.terms[0].position, 0);
        assert_eq!(query.terms[1].position, 1);
        assert_eq!(query.terms[2].position, 2);
    }

    #[test]
    fn test_query_graph_single_word() {
        let mut schema_builder = Schema::builder();
        let field = schema_builder.add_text_field("title", TEXT);
        let _schema = schema_builder.build();

        let query = QueryGraph::from_query_string("bluetooth", field);

        assert_eq!(query.term_count(), 1);
        assert_eq!(query.terms[0].position, 0);
    }
}
