mod cursor;
pub(crate) mod keywords;
mod phrase;
pub mod token;

use cursor::Cursor;
use keywords::lookup_keyword;
pub use token::{
    Accidental, DurationUnit, FrequencyUnit, LexError, Location, NoteName, Span, Token, TokenKind,
};

/// Lexer for the Lovelace music DSL.
pub struct Lexer<'a> {
    cursor: Cursor<'a>,
    preceded_by_whitespace: bool,
    phrase: phrase::PhraseScan,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            cursor: Cursor::new(source),
            preceded_by_whitespace: true,
            phrase: phrase::PhraseScan::default(),
        }
    }

    /// Tokenize the entire source into a vector.
    pub fn tokenize(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        loop {
            let token = self.next_token();
            let is_eof = matches!(token.kind, TokenKind::Eof);
            tokens.push(token);
            if is_eof {
                break;
            }
        }
        tokens
    }

    /// Get the next token.
    pub fn next_token(&mut self) -> Token {
        self.skip_whitespace();

        let start = self.cursor.location();
        let preceded_by_whitespace = self.preceded_by_whitespace;

        let Some(c) = self.cursor.peek() else {
            return self.make_token(TokenKind::Eof, start, preceded_by_whitespace);
        };

        let kind = match c {
            // Single-char tokens
            '{' => {
                self.cursor.advance();
                TokenKind::LBrace
            }
            '}' => {
                self.cursor.advance();
                TokenKind::RBrace
            }
            '[' => {
                self.cursor.advance();
                TokenKind::LBracket
            }
            ']' => {
                self.cursor.advance();
                TokenKind::RBracket
            }
            '(' => {
                self.cursor.advance();
                TokenKind::LParen
            }
            ')' => {
                self.cursor.advance();
                TokenKind::RParen
            }
            ',' => {
                self.cursor.advance();
                TokenKind::Comma
            }
            ';' => {
                self.cursor.advance();
                TokenKind::Semi
            }
            '^' => {
                self.cursor.advance();
                TokenKind::Caret
            }
            '%' => {
                self.cursor.advance();
                TokenKind::Percent
            }
            '~' => {
                self.cursor.advance();
                TokenKind::Tilde
            }
            '_' => self.lex_underscore_or_ident(),

            // Multi-char operators
            '@' => {
                self.cursor.advance();
                TokenKind::AtSign
            }
            ':' => {
                self.cursor.advance();
                TokenKind::Colon
            }
            '.' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '.').is_some() {
                    // Check for ..= inclusive range or ... spread/variadic
                    if self.cursor.advance_if(|c| c == '=').is_some() {
                        TokenKind::DotDotEq
                    } else if self.cursor.advance_if(|c| c == '.').is_some() {
                        TokenKind::DotDotDot
                    } else {
                        TokenKind::DotDot
                    }
                } else {
                    TokenKind::Dot
                }
            }
            '?' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '?').is_some() {
                    TokenKind::QuestionQuestion
                } else {
                    TokenKind::Question
                }
            }
            '!' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '=').is_some() {
                    TokenKind::BangEq
                } else {
                    TokenKind::Bang
                }
            }
            '=' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '=').is_some() {
                    TokenKind::EqEq
                } else {
                    TokenKind::Eq
                }
            }
            '<' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '=').is_some() {
                    TokenKind::LtEq
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '=').is_some() {
                    TokenKind::GtEq
                } else if self.cursor.advance_if(|c| c == '>').is_some() {
                    TokenKind::DoubleGt
                } else {
                    TokenKind::Gt
                }
            }
            '&' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '&').is_some() {
                    TokenKind::AmpAmp
                } else {
                    TokenKind::Amp
                }
            }
            '|' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '|').is_some() {
                    TokenKind::PipePipe
                } else if self.cursor.advance_if(|c| c == '>').is_some() {
                    TokenKind::PipeGt
                } else {
                    TokenKind::Pipe
                }
            }
            '+' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '=').is_some() {
                    TokenKind::PlusEq
                } else {
                    TokenKind::Plus
                }
            }
            '*' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '=').is_some() {
                    TokenKind::StarEq
                } else {
                    TokenKind::Star
                }
            }

            // Minus and arrow
            '-' => {
                self.cursor.advance();
                if self.cursor.advance_if(|c| c == '>').is_some() {
                    TokenKind::Arrow
                } else if self.cursor.advance_if(|c| c == '=').is_some() {
                    TokenKind::MinusEq
                } else {
                    TokenKind::Minus
                }
            }

            // Slash, comments
            '/' if self.phrase.at_ipa(start.line)
                && !matches!(self.cursor.peek_nth(1), Some('/' | '*')) => self.lex_ipa(),
            '/' => self.lex_slash_or_comment(),

            // String
            '"' => self.lex_string(),

            // Number or numeric literal
            '0'..='9' => self.lex_number(),

            // Identifier, keyword, or pitch
            c if is_ident_start(c) => self.lex_ident_or_pitch(),

            // Unknown
            _ => {
                self.cursor.advance();
                TokenKind::Error(LexError::UnexpectedChar(c))
            }
        };

        self.make_token(kind, start, preceded_by_whitespace)
    }

    fn make_token(&mut self, kind: TokenKind, start: Location, preceded: bool) -> Token {
        let end = self.cursor.location();
        self.phrase.see(&kind, start.line, end.line);
        self.preceded_by_whitespace = false;

        // Look ahead for whitespace
        let followed = self.peek_whitespace();

        Token {
            kind,
            span: Span::new(start, end),
            preceded_by_whitespace: preceded,
            followed_by_whitespace: followed,
        }
    }

    fn skip_whitespace(&mut self) {
        while self
            .cursor
            .peek()
            .is_some_and(|c| c.is_whitespace())
        {
            self.cursor.advance();
            self.preceded_by_whitespace = true;
        }
    }

    fn peek_whitespace(&self) -> bool {
        self.cursor.peek().is_some_and(|c| c.is_whitespace())
    }

    fn lex_slash_or_comment(&mut self) -> TokenKind {
        self.cursor.advance(); // consume '/'

        match self.cursor.peek() {
            Some('/') => {
                self.cursor.advance();
                // Check for doc comment
                if self.cursor.peek() == Some('/') {
                    self.cursor.advance();
                    let content = self.cursor.advance_while(|c| c != '\n').to_string();
                    TokenKind::DocComment(content.trim().to_string())
                } else {
                    let content = self.cursor.advance_while(|c| c != '\n').to_string();
                    TokenKind::LineComment(content.trim().to_string())
                }
            }
            Some('*') => {
                self.cursor.advance();
                self.lex_block_comment()
            }
            Some('=') => {
                self.cursor.advance();
                TokenKind::SlashEq
            }
            _ => TokenKind::Slash,
        }
    }

    fn lex_ipa(&mut self) -> TokenKind {
        self.cursor.advance();
        let content = self.cursor.advance_while(|c| !matches!(c, '/' | '\n' | '\r'));
        if self.cursor.advance_if(|c| c == '/').is_some() {
            TokenKind::Ipa(content.to_owned())
        } else {
            TokenKind::Error(LexError::UnterminatedIpa)
        }
    }

    fn lex_block_comment(&mut self) -> TokenKind {
        let mut content = String::new();
        let mut depth = 1;

        while depth > 0 {
            match self.cursor.peek() {
                Some('*') => {
                    self.cursor.advance();
                    if self.cursor.peek() == Some('/') {
                        self.cursor.advance();
                        depth -= 1;
                        if depth > 0 {
                            content.push_str("*/");
                        }
                    } else {
                        content.push('*');
                    }
                }
                Some('/') => {
                    self.cursor.advance();
                    if self.cursor.peek() == Some('*') {
                        self.cursor.advance();
                        depth += 1;
                        content.push_str("/*");
                    } else {
                        content.push('/');
                    }
                }
                Some(c) => {
                    self.cursor.advance();
                    content.push(c);
                }
                None => {
                    return TokenKind::Error(LexError::UnterminatedBlockComment);
                }
            }
        }

        TokenKind::BlockComment(content.trim().to_string())
    }

    fn lex_string(&mut self) -> TokenKind {
        self.cursor.advance(); // consume opening quote

        let mut value = String::new();

        loop {
            match self.cursor.peek() {
                Some('"') => {
                    self.cursor.advance();
                    return TokenKind::String(value);
                }
                Some('\\') => {
                    self.cursor.advance();
                    match self.cursor.advance() {
                        Some('n') => value.push('\n'),
                        Some('r') => value.push('\r'),
                        Some('t') => value.push('\t'),
                        Some('\\') => value.push('\\'),
                        Some('"') => value.push('"'),
                        Some(c) => return TokenKind::Error(LexError::InvalidEscape(c)),
                        None => return TokenKind::Error(LexError::UnterminatedString),
                    }
                }
                Some('\n') | None => {
                    return TokenKind::Error(LexError::UnterminatedString);
                }
                Some(c) => {
                    self.cursor.advance();
                    value.push(c);
                }
            }
        }
    }

    fn lex_number(&mut self) -> TokenKind {
        let start_pos = self.cursor.pos();
        let state = self.cursor.save_state();

        // Try to parse an additive ratio first (e.g., 3+3+2/8)
        if let Some(kind) = self.try_lex_additive_ratio() {
            return kind;
        }
        self.cursor.restore_state(state.clone());

        // Try to parse a time literal (e.g., 1:30, 0:01:30)
        if let Some(kind) = self.try_lex_time() {
            return kind;
        }
        self.cursor.restore_state(state);

        // Parse regular number
        let int_part = self.cursor.advance_while(|c| c.is_ascii_digit());
        let mut is_float = false;

        // Check for decimal part
        if self.cursor.peek() == Some('.') && self.cursor.peek_nth(1).is_some_and(|c| c.is_ascii_digit()) {
            self.cursor.advance(); // consume '.'
            self.cursor.advance_while(|c| c.is_ascii_digit());
            is_float = true;
        }

        let num_str = self.cursor.slice_from(start_pos);

        // Check for suffix
        if let Some(kind) = self.try_lex_numeric_suffix(num_str, is_float) {
            return kind;
        }

        // Check for ratio (no whitespace around /)
        // Since we don't skip whitespace within lex_number, if peek() == '/' then
        // there's no whitespace between the integer and '/'. After advancing past '/',
        // if peek() is a digit, there's no whitespace between '/' and the digit either.
        if !is_float && self.cursor.peek() == Some('/') {
            let saved = self.cursor.save_state();
            self.cursor.advance(); // consume '/'

            if self.cursor.peek().is_some_and(|c| c.is_ascii_digit()) {
                let denom_str = self.cursor.advance_while(|c| c.is_ascii_digit());
                if let (Ok(num), Ok(denom)) = (int_part.parse::<i64>(), denom_str.parse::<i64>()) {
                    return TokenKind::Ratio { num, denom };
                }
            }
            self.cursor.restore_state(saved);
        }

        // Plain number
        if is_float {
            match num_str.parse::<f64>() {
                Ok(v) => TokenKind::Float(v),
                Err(_) => TokenKind::Error(LexError::InvalidNumber(num_str.to_string())),
            }
        } else {
            match num_str.parse::<i64>() {
                Ok(v) => TokenKind::Integer(v),
                Err(_) => TokenKind::Error(LexError::InvalidNumber(num_str.to_string())),
            }
        }
    }

    fn try_lex_additive_ratio(&mut self) -> Option<TokenKind> {
        // Pattern: digit+(+digit+)+/digit+
        let mut parts = Vec::new();

        // First number
        let first = self.cursor.advance_while(|c| c.is_ascii_digit());
        if first.is_empty() {
            return None;
        }
        parts.push(first.parse::<i64>().ok()?);

        // Must have at least one +digit sequence
        if self.cursor.peek() != Some('+') {
            return None;
        }

        // Additional parts
        while self.cursor.peek() == Some('+') {
            self.cursor.advance();
            let part = self.cursor.advance_while(|c| c.is_ascii_digit());
            if part.is_empty() {
                return None;
            }
            parts.push(part.parse::<i64>().ok()?);
        }

        // Must have at least 2 parts to be additive
        if parts.len() < 2 {
            return None;
        }

        // Must have /denom
        if self.cursor.peek() != Some('/') {
            return None;
        }
        self.cursor.advance();

        let denom_str = self.cursor.advance_while(|c| c.is_ascii_digit());
        if denom_str.is_empty() {
            return None;
        }
        let denom = denom_str.parse::<i64>().ok()?;

        Some(TokenKind::AdditiveRatio { parts, denom })
    }

    fn try_lex_time(&mut self) -> Option<TokenKind> {
        // Pattern: digit+:digit+(:\digit+)?
        let first = self.cursor.advance_while(|c| c.is_ascii_digit());
        if first.is_empty() {
            return None;
        }

        if self.cursor.peek() != Some(':') {
            return None;
        }
        self.cursor.advance();

        let second = self.cursor.advance_while(|c| c.is_ascii_digit());
        if second.is_empty() {
            return None;
        }

        if self.cursor.peek() == Some(':') {
            self.cursor.advance();
            let third = self.cursor.advance_while(|c| c.is_ascii_digit());
            if third.is_empty() {
                return None;
            }

            // hours:minutes:seconds
            Some(TokenKind::Time {
                hours: Some(first.parse().ok()?),
                minutes: second.parse().ok()?,
                seconds: third.parse().ok()?,
            })
        } else {
            // minutes:seconds
            Some(TokenKind::Time {
                hours: None,
                minutes: first.parse().ok()?,
                seconds: second.parse().ok()?,
            })
        }
    }

    fn try_lex_numeric_suffix(&mut self, num_str: &str, _is_float: bool) -> Option<TokenKind> {
        let remaining = self.cursor.remaining().to_lowercase();

        // Check for frequency units
        if remaining.starts_with("khz") {
            self.cursor.advance();
            self.cursor.advance();
            self.cursor.advance();
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Frequency {
                value,
                unit: FrequencyUnit::Khz,
            });
        }
        if remaining.starts_with("hz") {
            self.cursor.advance();
            self.cursor.advance();
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Frequency {
                value,
                unit: FrequencyUnit::Hz,
            });
        }

        // Check for duration units
        if remaining.starts_with("ms") {
            self.cursor.advance();
            self.cursor.advance();
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Duration {
                value,
                unit: DurationUnit::Ms,
            });
        }
        if remaining.starts_with("bars") {
            self.cursor.advance();
            self.cursor.advance();
            self.cursor.advance();
            self.cursor.advance();
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Duration {
                value,
                unit: DurationUnit::Bars,
            });
        }
        // Singular "bar" — must come after "bars" so we don't half-match.
        // Guard against identifiers like "barrier".
        if remaining.starts_with("bar")
            && !remaining[3..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            self.cursor.advance();
            self.cursor.advance();
            self.cursor.advance();
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Duration {
                value,
                unit: DurationUnit::Bars,
            });
        }
        if remaining.starts_with("beats") {
            for _ in 0..5 {
                self.cursor.advance();
            }
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Duration {
                value,
                unit: DurationUnit::Beats,
            });
        }
        if remaining.starts_with("beat")
            && !remaining[4..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            for _ in 0..4 {
                self.cursor.advance();
            }
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Duration {
                value,
                unit: DurationUnit::Beats,
            });
        }
        // 's' must come after 'ms' and 'bars' checks
        if remaining.starts_with('s') && !remaining.starts_with("sample") && !remaining.starts_with("synth") && !remaining.starts_with("section") && !remaining.starts_with("song") {
            self.cursor.advance();
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Duration {
                value,
                unit: DurationUnit::S,
            });
        }

        // Check for decibel
        if remaining.starts_with("db") {
            self.cursor.advance();
            self.cursor.advance();
            let value: f64 = num_str.parse().ok()?;
            return Some(TokenKind::Decibel(value));
        }

        // Octaves, as an amount: `2oct`. Not the start of a longer word.
        if remaining.starts_with("oct") && !remaining[3..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            for _ in 0..3 {
                self.cursor.advance();
            }
            return Some(TokenKind::Octaves(num_str.parse().ok()?));
        }

        // A percent, as an amount: `40%`. With an operand right after it,
        // as in `10%3`, the `%` is the remainder operator.
        if remaining.starts_with('%') && !remaining[1..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '(' || c == '.') {
            self.cursor.advance();
            return Some(TokenKind::PercentOf(num_str.parse().ok()?));
        }

        None
    }

    fn lex_ident_or_pitch(&mut self) -> TokenKind {
        let start_pos = self.cursor.pos();

        // Check for pitch pattern: [A-G][#b]?[0-9]
        let first = self.cursor.peek().unwrap();
        if matches!(first, 'A'..='G') {
            if let Some(kind) = self.try_lex_pitch() {
                return kind;
            }
        }

        // Regular identifier
        self.cursor.advance_while(is_ident_continue);
        let ident = self.cursor.slice_from(start_pos);

        // Check for keyword
        if let Some(keyword) = lookup_keyword(ident) {
            return keyword;
        }

        // Check for 'r' rest literal in patterns
        if ident == "r" {
            // 'r' by itself might be a rest, but we return it as Ident
            // and let the parser handle context
        }

        // Check for drum trigger 'x' in drum patterns
        if ident == "x" {
            // Same, let parser handle it
        }

        TokenKind::Ident(ident.to_string())
    }

    fn try_lex_pitch(&mut self) -> Option<TokenKind> {
        let state = self.cursor.save_state();

        // Note name
        let note_char = self.cursor.advance()?;
        let note = match note_char {
            'A' => NoteName::A,
            'B' => NoteName::B,
            'C' => NoteName::C,
            'D' => NoteName::D,
            'E' => NoteName::E,
            'F' => NoteName::F,
            'G' => NoteName::G,
            _ => {
                self.cursor.restore_state(state);
                return None;
            }
        };

        // Optional accidental
        let accidental = match self.cursor.peek() {
            Some('#') => {
                self.cursor.advance();
                Some(Accidental::Sharp)
            }
            Some('b') => {
                // Check it's not the start of an identifier like "Bb". An
                // octave follows a real flat — a digit, or the `-1` below C0.
                let starts_octave = self.cursor.peek_nth(1).is_some_and(|c| c.is_ascii_digit())
                    || (self.cursor.peek_nth(1) == Some('-') && self.cursor.peek_nth(2) == Some('1'));
                if starts_octave {
                    self.cursor.advance();
                    Some(Accidental::Flat)
                } else {
                    None
                }
            }
            _ => None,
        };

        // Octave (required). A single digit for 0–9, or the literal `-1` for
        // the octave below C0 — MIDI 0–11. Only `-1` is accepted, not `-N`
        // generally: it is the only negative octave MIDI has, and keeping the
        // rule this narrow means `x-2` still lexes as subtraction.
        let negative = self.cursor.peek() == Some('-') && self.cursor.peek_nth(1) == Some('1');
        if negative {
            self.cursor.advance();
        }
        let octave_char = self.cursor.peek();
        if !octave_char.is_some_and(|c| c.is_ascii_digit()) {
            self.cursor.restore_state(state);
            return None;
        }
        self.cursor.advance();
        let magnitude = octave_char.unwrap().to_digit(10).unwrap() as i8;
        let octave = if negative { -magnitude } else { magnitude };

        // Must NOT have trailing alphanumeric (distinguishes C4 from Cmaj7)
        if self.cursor.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            self.cursor.restore_state(state);
            return None;
        }

        Some(TokenKind::Pitch {
            note,
            accidental,
            octave,
        })
    }

    fn lex_underscore_or_ident(&mut self) -> TokenKind {
        let start_pos = self.cursor.pos();
        self.cursor.advance(); // consume '_'

        // Check if more identifier characters follow
        if self.cursor.peek().is_some_and(is_ident_continue) {
            self.cursor.advance_while(is_ident_continue);
            let ident = self.cursor.slice_from(start_pos);
            TokenKind::Ident(ident.to_string())
        } else {
            // Just a lone underscore
            TokenKind::Underscore
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(source: &str) -> Vec<TokenKind> {
        let mut lexer = Lexer::new(source);
        lexer
            .tokenize()
            .into_iter()
            .map(|t| t.kind)
            .filter(|k| !matches!(k, TokenKind::Eof))
            .collect()
    }

    #[test]
    fn test_simple_tokens() {
        assert_eq!(lex("{ } [ ] ( )"), vec![
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::LBracket,
            TokenKind::RBracket,
            TokenKind::LParen,
            TokenKind::RParen,
        ]);
    }

    #[test]
    fn test_operators() {
        assert_eq!(lex("+ - * / -> |> >>"), vec![
            TokenKind::Plus,
            TokenKind::Minus,
            TokenKind::Star,
            TokenKind::Slash,
            TokenKind::Arrow,
            TokenKind::PipeGt,
            TokenKind::DoubleGt,
        ]);
    }

    #[test]
    fn test_keywords() {
        assert_eq!(lex("fn let synth pattern"), vec![
            TokenKind::Fn,
            TokenKind::Let,
            TokenKind::Synth,
            TokenKind::Pattern,
        ]);
    }

    #[test]
    fn test_identifiers() {
        assert_eq!(lex("foo bar_baz _test"), vec![
            TokenKind::Ident("foo".to_string()),
            TokenKind::Ident("bar_baz".to_string()),
            TokenKind::Ident("_test".to_string()),
        ]);
    }

    #[test]
    fn test_numbers() {
        assert_eq!(lex("42 2.5"), vec![
            TokenKind::Integer(42),
            TokenKind::Float(2.5),
        ]);
    }

    #[test]
    fn test_string() {
        assert_eq!(lex(r#""hello" "with\nescape""#), vec![
            TokenKind::String("hello".to_string()),
            TokenKind::String("with\nescape".to_string()),
        ]);
    }

    #[test]
    fn test_comments() {
        assert_eq!(lex("// line comment\n42"), vec![
            TokenKind::LineComment("line comment".to_string()),
            TokenKind::Integer(42),
        ]);
    }

    #[test]
    fn test_doc_comment() {
        assert_eq!(lex("/// doc comment\n42"), vec![
            TokenKind::DocComment("doc comment".to_string()),
            TokenKind::Integer(42),
        ]);
    }

    #[test]
    fn test_block_comment() {
        assert_eq!(lex("/* block */ 42"), vec![
            TokenKind::BlockComment("block".to_string()),
            TokenKind::Integer(42),
        ]);
    }

    #[test]
    fn test_pitch_literals() {
        assert_eq!(lex("C4 F#3 Bb2"), vec![
            TokenKind::Pitch { note: NoteName::C, accidental: None, octave: 4 },
            TokenKind::Pitch { note: NoteName::F, accidental: Some(Accidental::Sharp), octave: 3 },
            TokenKind::Pitch { note: NoteName::B, accidental: Some(Accidental::Flat), octave: 2 },
        ]);
    }

    #[test]
    fn octave_minus_one_lexes_as_a_pitch() {
        // MIDI 0–11. The DAW emitter writes these, so the lexer must read them.
        assert_eq!(lex("C-1 F#-1 Bb-1"), vec![
            TokenKind::Pitch { note: NoteName::C, accidental: None, octave: -1 },
            TokenKind::Pitch { note: NoteName::F, accidental: Some(Accidental::Sharp), octave: -1 },
            TokenKind::Pitch { note: NoteName::B, accidental: Some(Accidental::Flat), octave: -1 },
        ]);
    }

    #[test]
    fn a_pitch_minus_a_number_is_still_subtraction() {
        // The `-1` rule must not swallow arithmetic on a real pitch...
        assert_eq!(lex("C4-1"), vec![
            TokenKind::Pitch { note: NoteName::C, accidental: None, octave: 4 },
            TokenKind::Minus,
            TokenKind::Integer(1),
        ]);
        // ...nor turn a bare identifier into one for any octave but -1.
        assert_eq!(lex("C-2"), vec![
            TokenKind::Ident("C".to_string()),
            TokenKind::Minus,
            TokenKind::Integer(2),
        ]);
    }

    #[test]
    fn test_pitch_vs_ident() {
        // Cmaj7 should be an identifier, not a pitch
        assert_eq!(lex("Cmaj7"), vec![
            TokenKind::Ident("Cmaj7".to_string()),
        ]);
    }

    #[test]
    fn test_frequency() {
        assert_eq!(lex("440hz 2.5khz"), vec![
            TokenKind::Frequency { value: 440.0, unit: FrequencyUnit::Hz },
            TokenKind::Frequency { value: 2.5, unit: FrequencyUnit::Khz },
        ]);
    }

    #[test]
    fn test_duration() {
        assert_eq!(lex("100ms 2.5s 8bars"), vec![
            TokenKind::Duration { value: 100.0, unit: DurationUnit::Ms },
            TokenKind::Duration { value: 2.5, unit: DurationUnit::S },
            TokenKind::Duration { value: 8.0, unit: DurationUnit::Bars },
        ]);
    }

    #[test]
    fn test_decibel() {
        assert_eq!(lex("-6db +3db"), vec![
            TokenKind::Minus,
            TokenKind::Decibel(6.0),
            TokenKind::Plus,
            TokenKind::Decibel(3.0),
        ]);
    }

    #[test]
    fn test_ratio_vs_division() {
        // No spaces = ratio
        assert_eq!(lex("4/4"), vec![
            TokenKind::Ratio { num: 4, denom: 4 },
        ]);

        // Spaces = division
        assert_eq!(lex("4 / 4"), vec![
            TokenKind::Integer(4),
            TokenKind::Slash,
            TokenKind::Integer(4),
        ]);
    }

    #[test]
    fn test_additive_ratio() {
        assert_eq!(lex("3+3+2/8"), vec![
            TokenKind::AdditiveRatio { parts: vec![3, 3, 2], denom: 8 },
        ]);
    }

    #[test]
    fn test_time_literal() {
        assert_eq!(lex("1:30 0:01:30"), vec![
            TokenKind::Time { hours: None, minutes: 1, seconds: 30 },
            TokenKind::Time { hours: Some(0), minutes: 1, seconds: 30 },
        ]);
    }

    #[test]
    fn test_whitespace_flags() {
        let mut lexer = Lexer::new("a + b");
        let tokens = lexer.tokenize();

        // 'a' is preceded by whitespace (start of file)
        assert!(tokens[0].preceded_by_whitespace);
        // 'a' is followed by whitespace
        assert!(tokens[0].followed_by_whitespace);
        // '+' is preceded by whitespace
        assert!(tokens[1].preceded_by_whitespace);
        // '+' is followed by whitespace
        assert!(tokens[1].followed_by_whitespace);
    }

    #[test]
    fn test_comparison_operators() {
        assert_eq!(lex("< <= > >= == !="), vec![
            TokenKind::Lt,
            TokenKind::LtEq,
            TokenKind::Gt,
            TokenKind::GtEq,
            TokenKind::EqEq,
            TokenKind::BangEq,
        ]);
    }

    #[test]
    fn test_logical_operators() {
        assert_eq!(lex("&& ||"), vec![
            TokenKind::AmpAmp,
            TokenKind::PipePipe,
        ]);
    }

    #[test]
    fn test_complex_expression() {
        let tokens = lex("lead plays melody -> reverb(size: 0.3)");
        assert_eq!(tokens, vec![
            TokenKind::Ident("lead".to_string()),
            TokenKind::Plays,
            TokenKind::Ident("melody".to_string()),
            TokenKind::Arrow,
            TokenKind::Ident("reverb".to_string()),
            TokenKind::LParen,
            TokenKind::Ident("size".to_string()),
            TokenKind::Colon,
            TokenKind::Float(0.3),
            TokenKind::RParen,
        ]);
    }
}
