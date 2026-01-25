//! Parser error types and diagnostics.

use crate::lexer::Span;
use std::fmt;

/// A parsing error with location information.
#[derive(Debug, Clone)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
    pub kind: ParseErrorKind,
}

impl ParseError {
    pub fn new(message: impl Into<String>, span: Span, kind: ParseErrorKind) -> Self {
        Self {
            message: message.into(),
            span,
            kind,
        }
    }

    pub fn unexpected_token(expected: Vec<String>, found: String, span: Span) -> Self {
        let message = if expected.len() == 1 {
            format!("expected {}, found {}", expected[0], found)
        } else {
            format!("expected one of {}, found {}", expected.join(", "), found)
        };
        Self::new(
            message,
            span,
            ParseErrorKind::UnexpectedToken { expected, found },
        )
    }

    pub fn unexpected_eof(span: Span) -> Self {
        Self::new("unexpected end of file", span, ParseErrorKind::UnexpectedEof)
    }

    pub fn missing_delimiter(opening: impl Into<String>, span: Span) -> Self {
        let opening = opening.into();
        Self::new(
            format!("unclosed {}", opening),
            span,
            ParseErrorKind::MissingDelimiter { opening },
        )
    }

    pub fn custom(message: impl Into<String>, span: Span) -> Self {
        let message = message.into();
        Self::new(
            message.clone(),
            span,
            ParseErrorKind::Custom(message),
        )
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}",
            self.span.start.line, self.span.start.column, self.message
        )
    }
}

impl std::error::Error for ParseError {}

/// Categories of parse errors.
#[derive(Debug, Clone)]
pub enum ParseErrorKind {
    /// Found a token that wasn't expected.
    UnexpectedToken {
        expected: Vec<String>,
        found: String,
    },
    /// Hit EOF when more tokens were expected.
    UnexpectedEof,
    /// A delimiter (brace, paren, bracket) was never closed.
    MissingDelimiter {
        opening: String,
    },
    /// A custom error message for special cases.
    Custom(String),
}

/// Result of parsing: the AST (if any) plus collected errors.
#[derive(Debug)]
pub struct ParseResult<T> {
    pub ast: Option<T>,
    pub errors: Vec<ParseError>,
}

impl<T> ParseResult<T> {
    pub fn ok(ast: T) -> Self {
        Self {
            ast: Some(ast),
            errors: Vec::new(),
        }
    }

    pub fn with_errors(ast: T, errors: Vec<ParseError>) -> Self {
        Self {
            ast: Some(ast),
            errors,
        }
    }

    pub fn failed(errors: Vec<ParseError>) -> Self {
        Self { ast: None, errors }
    }

    pub fn is_ok(&self) -> bool {
        self.ast.is_some() && self.errors.is_empty()
    }

    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Location;

    fn test_span() -> Span {
        Span::new(Location::new(0, 1, 1), Location::new(1, 1, 2))
    }

    #[test]
    fn test_unexpected_token_single() {
        let err = ParseError::unexpected_token(
            vec!["identifier".to_string()],
            "+".to_string(),
            test_span(),
        );
        assert_eq!(err.message, "expected identifier, found +");
    }

    #[test]
    fn test_unexpected_token_multiple() {
        let err = ParseError::unexpected_token(
            vec!["identifier".to_string(), "number".to_string()],
            "+".to_string(),
            test_span(),
        );
        assert!(err.message.contains("expected one of"));
    }

    #[test]
    fn test_parse_result() {
        let result: ParseResult<i32> = ParseResult::ok(42);
        assert!(result.is_ok());
        assert!(!result.has_errors());
    }
}
