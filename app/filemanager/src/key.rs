//! A module for `key` parameter with glob support.

use wildcard::{Wildcard, WildcardToken};

use crate::Error;

/// The keys a query matches.
///
/// `*` matches any characters, including none, and `?` matches exactly one. `\` escapes `*`, `?`
/// and `\` only. Matching is case-sensitive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyFilter {
    /// An exact key only.
    Exact(String),
    /// Keys that start with a prefix.
    Prefix(String),
    /// Keys that match a pattern.
    Pattern(KeyPattern),
}

impl KeyFilter {
    /// Reads a key filter with escapes removed from exact keys and prefixes.
    pub fn parse(glob: &str) -> Result<Self, Error> {
        let glob: Vec<char> = glob.chars().collect();
        let wildcard =
            Wildcard::new(&glob).map_err(|error| Error::InvalidParams(error.to_string()))?;
        let mut tokens: Vec<_> = wildcard.parsed().collect();
        
        // `**` matches the same as `*`.
        tokens.dedup_by(|a, b| {
            *a == WildcardToken::MetasymbolAny && *b == WildcardToken::MetasymbolAny
        });

        // Extracts the literal text before the first wildcard.
        let literal_len = tokens
            .iter()
            .take_while(|token| !token.is_metasymbol())
            .count();
        let (literal, rest) = tokens.split_at(literal_len);
        let literal = literal
            .iter()
            .filter_map(|token| match token {
                WildcardToken::Symbol(symbol) => Some(*symbol),
                _ => None,
            })
            .collect();

        if rest.is_empty() {
            Ok(Self::Exact(literal))
        } else if rest
            .iter()
            .all(|token| *token == WildcardToken::MetasymbolAny)
        {
            Ok(Self::Prefix(literal))
        } else {
            Ok(Self::Pattern(KeyPattern(tokens)))
        }
    }
}

/// A glob with wildcards other than one trailing `*`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPattern(Vec<WildcardToken<char>>);

impl KeyPattern {
    /// The pattern for SQL `LIKE … ESCAPE '\'`. The literal `%`, `_` and `\` are escaped.
    pub fn to_like(&self) -> String {
        let mut like = String::new();
        for token in &self.0 {
            match token {
                WildcardToken::MetasymbolAny => like.push('%'),
                WildcardToken::MetasymbolOne => like.push('_'),
                WildcardToken::Symbol(symbol) => {
                    if matches!(symbol, '%' | '_' | '\\') {
                        like.push('\\');
                    }
                    like.push(*symbol);
                }
            }
        }
        like
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn like(glob: &str) -> String {
        match KeyFilter::parse(glob).unwrap() {
            KeyFilter::Pattern(pattern) => pattern.to_like(),
            other => panic!("{glob} isn't a pattern: {other:?}"),
        }
    }

    #[test]
    fn plain_key_exact() {
        assert_eq!(
            KeyFilter::parse("a/b.bam").unwrap(),
            KeyFilter::Exact("a/b.bam".into())
        );
    }

    #[test]
    fn escaped_wildcards_literal() {
        assert_eq!(
            KeyFilter::parse(r"a\*b\?c\\d").unwrap(),
            KeyFilter::Exact(r"a*b?c\d".into())
        );
    }

    #[test]
    fn trailing_star_is_prefix() {
        for (glob, prefix) in [
            ("runs/2024/*", "runs/2024/"),
            ("runs/**", "runs/"),
            ("*", ""),
            (r"a\**", "a*"),
        ] {
            assert_eq!(
                KeyFilter::parse(glob).unwrap(),
                KeyFilter::Prefix(prefix.into()),
                "{glob}"
            );
        }
    }

    #[test]
    fn other_wildcards_are_pattern() {
        assert_eq!(like("*/run?/*.bam"), "%/run_/%.bam");
        assert_eq!(like("a*b"), "a%b");
        assert_eq!(like("?"), "_");
        assert_eq!(like("a?*"), "a_%");
    }

    #[test]
    fn like_escapes_literal() {
        assert_eq!(like("50%_off/*.bam"), r"50\%\_off/%.bam");
        assert_eq!(like(r"a\*b\?c\\d*e"), r"a*b?c\\d%e");
    }

    #[test]
    fn bad_escapes_invalid() {
        for glob in [r"a\b", r"\n*", r"a\", r"a*\"] {
            let result = KeyFilter::parse(glob);

            assert!(
                matches!(result, Err(Error::InvalidParams(_))),
                "{glob}: {result:?}"
            );
        }
    }

    #[test]
    fn repeated_stars_are_one() {
        assert_eq!(like("a**b"), "a%b");
    }
}
