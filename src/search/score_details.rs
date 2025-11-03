/// Metadata about why a document scored the way it did in bucket sort.
///
/// Each ranking rule produces a `ScoreDetails` that explains the score
/// for that specific criterion. The complete score is a vector of these details,
/// compared lexicographically.
#[derive(Debug, Clone, PartialEq)]
pub enum ScoreDetails {
    /// Number of words matched out of total query words
    Words(Words),
    /// Number of typos (lower is better)
    Typo(Typo),
    /// Proximity of matched words (lower distance is better)
    Proximity(Proximity),
    /// Which field matched (lower field ID is better)
    Attribute(Attribute),
    /// Exactness of match (exact > prefix)
    Exactness(Exactness),
    /// Custom sort value
    Sort(Sort),
    /// Skipped (when time budget exceeded or not applicable)
    Skipped,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub matching_words: u32,
    pub max_matching_words: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Typo {
    /// Number of typos (0, 1, or 2)
    pub typo_count: u8,
    /// Maximum typo count for this search
    pub max_typo_count: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proximity {
    /// 1 = adjacent, higher = farther apart
    pub proximity: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    /// Field ID (0 = highest priority field, e.g., name)
    pub field_id: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exactness {
    pub exact_words: u32,
    pub max_exact_words: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sort {
    /// Custom sort value (e.g., price, rating)
    pub value: f64,
}

impl ScoreDetails {
    /// Compute a global score for ranking score threshold.
    /// This is for filtering, NOT for lexicographic comparison.
    pub fn global_score<'a>(scores: impl Iterator<Item = &'a ScoreDetails>) -> f64 {
        scores.map(|s| s.normalized_score()).sum()
    }

    /// Normalize this score detail to 0.0-1.0 range
    fn normalized_score(&self) -> f64 {
        match self {
            ScoreDetails::Words(w) => {
                if w.max_matching_words == 0 {
                    0.0
                } else {
                    w.matching_words as f64 / w.max_matching_words as f64
                }
            }
            ScoreDetails::Typo(t) => {
                if t.max_typo_count == 0 {
                    1.0
                } else {
                    // Invert: 0 typos = 1.0, max typos = 0.0
                    1.0 - (t.typo_count as f64 / t.max_typo_count as f64)
                }
            }
            ScoreDetails::Proximity(p) => {
                // Lower proximity is better; 1 = perfect (1.0), higher = worse
                1.0 / p.proximity as f64
            }
            ScoreDetails::Attribute(a) => {
                // Lower field ID is better; normalize inversely
                1.0 / (a.field_id as f64 + 1.0)
            }
            ScoreDetails::Exactness(e) => {
                if e.max_exact_words == 0 {
                    0.0
                } else {
                    e.exact_words as f64 / e.max_exact_words as f64
                }
            }
            ScoreDetails::Sort(s) => s.value,
            ScoreDetails::Skipped => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_typo_normalized_score() {
        let typo0 = ScoreDetails::Typo(Typo {
            typo_count: 0,
            max_typo_count: 2,
        });
        assert_eq!(typo0.normalized_score(), 1.0);

        let typo1 = ScoreDetails::Typo(Typo {
            typo_count: 1,
            max_typo_count: 2,
        });
        assert_eq!(typo1.normalized_score(), 0.5);

        let typo2 = ScoreDetails::Typo(Typo {
            typo_count: 2,
            max_typo_count: 2,
        });
        assert_eq!(typo2.normalized_score(), 0.0);
    }

    #[test]
    fn test_global_score() {
        let scores = vec![
            ScoreDetails::Typo(Typo {
                typo_count: 0,
                max_typo_count: 2,
            }),
            ScoreDetails::Words(Words {
                matching_words: 2,
                max_matching_words: 2,
            }),
        ];

        let global = ScoreDetails::global_score(scores.iter());
        assert_eq!(global, 2.0); // 1.0 + 1.0
    }
}
