//! Pratt-style expression parsing for Lovelace.

use crate::lexer::{Token, TokenKind};

use super::ast::{
    BinaryOp, CallArg, Expr, MatchArm, Param, Pattern, Spanned, TypeExpr, UnaryOp,
};
use super::error::ParseError;
use super::Parser;

/// Operator precedence levels (lower number = lower precedence).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Precedence {
    None = 0,
    Arrow = 1,      // ->
    Sequence = 2,   // >>
    NullCoalesce = 3, // ??
    Or = 4,         // ||
    And = 5,        // &&
    Equality = 6,   // == !=
    Comparison = 7, // < <= > >=
    Range = 8,      // ..
    Modulation = 9, // ~ (with spaces)
    Term = 10,      // + -
    Factor = 11,    // * / %
    Pipe = 12,      // |>
    Power = 13,     // ^
    Unary = 14,     // - ! @ ~
    Postfix = 15,   // call, member, index
}

impl Precedence {
    fn next(self) -> Self {
        match self {
            Precedence::None => Precedence::Arrow,
            Precedence::Arrow => Precedence::Sequence,
            Precedence::Sequence => Precedence::NullCoalesce,
            Precedence::NullCoalesce => Precedence::Or,
            Precedence::Or => Precedence::And,
            Precedence::And => Precedence::Equality,
            Precedence::Equality => Precedence::Comparison,
            Precedence::Comparison => Precedence::Range,
            Precedence::Range => Precedence::Modulation,
            Precedence::Modulation => Precedence::Term,
            Precedence::Term => Precedence::Factor,
            Precedence::Factor => Precedence::Pipe,
            Precedence::Pipe => Precedence::Power,
            Precedence::Power => Precedence::Unary,
            Precedence::Unary => Precedence::Postfix,
            Precedence::Postfix => Precedence::Postfix,
        }
    }
}

/// Get the precedence of an infix operator.
fn infix_precedence(kind: &TokenKind) -> Option<Precedence> {
    match kind {
        TokenKind::Arrow => Some(Precedence::Arrow),
        TokenKind::DoubleGt => Some(Precedence::Sequence),
        TokenKind::QuestionQuestion => Some(Precedence::NullCoalesce),
        TokenKind::PipePipe => Some(Precedence::Or),
        TokenKind::AmpAmp => Some(Precedence::And),
        TokenKind::EqEq | TokenKind::BangEq => Some(Precedence::Equality),
        TokenKind::Lt | TokenKind::LtEq | TokenKind::Gt | TokenKind::GtEq => {
            Some(Precedence::Comparison)
        }
        TokenKind::DotDot | TokenKind::DotDotEq => Some(Precedence::Range),
        TokenKind::Tilde => Some(Precedence::Modulation),
        TokenKind::Plus | TokenKind::Minus => Some(Precedence::Term),
        TokenKind::Star | TokenKind::Slash | TokenKind::Percent => Some(Precedence::Factor),
        TokenKind::PipeGt => Some(Precedence::Pipe),
        TokenKind::Caret => Some(Precedence::Power),
        TokenKind::AtSign => Some(Precedence::Power), // @ binds tightly for freq qualification
        _ => None,
    }
}

/// Check if an operator is right-associative.
fn is_right_associative(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Caret | TokenKind::QuestionQuestion)
}

/// Convert token to binary operator.
fn token_to_binary_op(kind: &TokenKind) -> Option<BinaryOp> {
    match kind {
        TokenKind::Plus => Some(BinaryOp::Add),
        TokenKind::Minus => Some(BinaryOp::Sub),
        TokenKind::Star => Some(BinaryOp::Mul),
        TokenKind::Slash => Some(BinaryOp::Div),
        TokenKind::Percent => Some(BinaryOp::Mod),
        TokenKind::Caret => Some(BinaryOp::Pow),
        TokenKind::EqEq => Some(BinaryOp::Eq),
        TokenKind::BangEq => Some(BinaryOp::Ne),
        TokenKind::Lt => Some(BinaryOp::Lt),
        TokenKind::LtEq => Some(BinaryOp::Le),
        TokenKind::Gt => Some(BinaryOp::Gt),
        TokenKind::GtEq => Some(BinaryOp::Ge),
        TokenKind::AmpAmp => Some(BinaryOp::And),
        TokenKind::PipePipe => Some(BinaryOp::Or),
        TokenKind::QuestionQuestion => Some(BinaryOp::NullCoalesce),
        TokenKind::Arrow => Some(BinaryOp::Arrow),
        TokenKind::DoubleGt => Some(BinaryOp::Sequence),
        TokenKind::PipeGt => Some(BinaryOp::Pipe),
        TokenKind::DotDot => Some(BinaryOp::Range),
        TokenKind::DotDotEq => Some(BinaryOp::RangeInclusive),
        TokenKind::AtSign => Some(BinaryOp::At),
        TokenKind::Tilde => Some(BinaryOp::Modulate),
        _ => None,
    }
}

impl<'a> Parser<'a> {
    /// Parse an expression.
    pub fn parse_expr(&mut self) -> Result<Spanned<Expr>, ParseError> {
        self.parse_expr_with_precedence(Precedence::None)
    }

    /// Parse a note/rest *duration* expression.
    ///
    /// Accepts atomic duration forms — a ratio token like `1/4`, an integer
    /// like `8`, a parenthesised expression like `(1/4 + 1/8)`, or a duration
    /// literal like `1bar`. A trailing `(` is **not** consumed as a call:
    /// in `C4:1/4(velocity: 0.8)` the `(...)` is a note-attribute list, not
    /// a function call on the ratio (PL-000018).
    ///
    /// `*` is reserved at this position for pattern repetition (`C4:1/4 * 2`
    /// = two quarter notes), so this routine stops before any Factor-level
    /// infix op. Users who want duration arithmetic can wrap in parens.
    pub(crate) fn parse_pattern_duration(&mut self) -> Result<Spanned<Expr>, ParseError> {
        self.parse_prefix()
    }

    /// Parse an expression with a minimum precedence.
    pub(crate) fn parse_expr_with_precedence(
        &mut self,
        min_prec: Precedence,
    ) -> Result<Spanned<Expr>, ParseError> {
        let mut left = self.parse_prefix()?;

        loop {
            // Check for postfix operators first
            if self.check(&TokenKind::LParen)
                || self.check(&TokenKind::LBracket)
                || self.check(&TokenKind::Dot)
                || self.check(&TokenKind::Colon)
            {
                if min_prec <= Precedence::Postfix {
                    // `(` or `[` on a later line than the current expression starts a
                    // new statement rather than a postfix call/index on the previous one.
                    // This prevents `let x = 0.5\n(x)` being read as `0.5(x)` and
                    // `for { }\n[mn, mx]` being read as `(for result)[mn, mx]`.
                    // `.` and `:` are still allowed across lines as property access /
                    // duration suffixes are unambiguously postfix.
                    if (self.check(&TokenKind::LParen) || self.check(&TokenKind::LBracket))
                        && self.peek().span.start.line > left.span.end.line
                    {
                        break;
                    }
                    left = self.parse_postfix(left)?;
                    continue;
                }
            }

            // Check for `as` type cast: `expr as type_name`
            // Type names are always identifiers in Lovelace (float, int, string, bool)
            if self.check(&TokenKind::As) && min_prec <= Precedence::Postfix {
                self.advance(); // consume `as`
                let ty_token = self.expect_ident()?;
                let ty_name = self.token_to_string(&ty_token);
                let end_span = ty_token.span;
                let span = self.span_from(left.span, end_span);
                left = Spanned::new(
                    Expr::Cast { expr: Box::new(left), ty: ty_name },
                    span,
                );
                continue;
            }

            // Check for `with` keyword (postfix modifier)
            if self.check(&TokenKind::With) && min_prec <= Precedence::Postfix {
                left = self.parse_with(left)?;
                continue;
            }

            // Check for `at` keyword (timing). An `at` before a colon is the
            // name of the next object field, as in `{ length: 0.45 at: 1.2 }`,
            // where fields have no comma between them.
            let at_is_field_name =
                matches!(self.peek_nth(1).map(|token| &token.kind), Some(TokenKind::Colon));
            if self.check(&TokenKind::At) && !at_is_field_name && min_prec <= Precedence::Postfix {
                left = self.parse_at_expr(left)?;
                continue;
            }

            // Check for infix operators
            let Some(prec) = infix_precedence(&self.peek().kind) else {
                break;
            };

            if prec < min_prec {
                break;
            }

            left = self.parse_infix(left, prec)?;
        }

        Ok(left)
    }

    /// Parse a prefix expression (literals, unary ops, atoms).
    fn parse_prefix(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let token = self.peek().clone();
        let start_span = token.span;

        match &token.kind {
            // Literals
            TokenKind::Integer(n) => {
                let n = *n;
                self.advance();
                Ok(Spanned::new(Expr::Integer(n), start_span))
            }
            TokenKind::Float(n) => {
                let n = *n;
                self.advance();
                Ok(Spanned::new(Expr::Float(n), start_span))
            }
            TokenKind::String(s) => {
                let s = s.clone();
                self.advance();
                Ok(Spanned::new(Expr::String(s), start_span))
            }
            TokenKind::True => {
                self.advance();
                Ok(Spanned::new(Expr::Bool(true), start_span))
            }
            TokenKind::False => {
                self.advance();
                Ok(Spanned::new(Expr::Bool(false), start_span))
            }
            TokenKind::None => {
                self.advance();
                Ok(Spanned::new(Expr::None, start_span))
            }
            TokenKind::Pitch {
                note,
                accidental,
                octave,
            } => {
                let pitch = Expr::Pitch {
                    note: *note,
                    accidental: *accidental,
                    octave: *octave,
                };
                self.advance();
                Ok(Spanned::new(pitch, start_span))
            }
            TokenKind::Frequency { value, unit } => {
                let expr = Expr::Frequency {
                    value: *value,
                    unit: *unit,
                };
                self.advance();
                Ok(Spanned::new(expr, start_span))
            }
            TokenKind::Duration { value, unit } => {
                let expr = Expr::Duration {
                    value: *value,
                    unit: *unit,
                };
                self.advance();
                Ok(Spanned::new(expr, start_span))
            }
            TokenKind::Decibel(v) => {
                let v = *v;
                self.advance();
                Ok(Spanned::new(Expr::Decibel(v), start_span))
            }
            TokenKind::Octaves(v) => {
                let v = *v;
                self.advance();
                Ok(Spanned::new(Expr::Octaves(v), start_span))
            }
            TokenKind::PercentOf(v) => {
                let v = *v;
                self.advance();
                Ok(Spanned::new(Expr::Percent(v), start_span))
            }
            TokenKind::Ratio { num, denom } => {
                let expr = Expr::Ratio {
                    num: *num,
                    denom: *denom,
                };
                self.advance();
                Ok(Spanned::new(expr, start_span))
            }
            TokenKind::AdditiveRatio { parts, denom } => {
                let expr = Expr::AdditiveRatio {
                    parts: parts.clone(),
                    denom: *denom,
                };
                self.advance();
                Ok(Spanned::new(expr, start_span))
            }
            TokenKind::Time {
                hours,
                minutes,
                seconds,
            } => {
                let expr = Expr::Time {
                    hours: *hours,
                    minutes: *minutes,
                    seconds: *seconds,
                };
                self.advance();
                Ok(Spanned::new(expr, start_span))
            }

            // Identifiers
            TokenKind::Ident(name) => {
                let name = name.clone();

                // Check for music-specific keywords that look like identifiers
                if name == "line" {
                    return self.parse_line();
                }
                if name == "curve" {
                    return self.parse_curve();
                }
                if name == "kit" && self.peek_nth(1).map(|t| &t.kind) == Some(&TokenKind::LBrace) {
                    return self.parse_kit();
                }

                self.advance();

                // Check for key specification: `C major`, `F# minor`
                if self.check_ident("major") || self.check_ident("minor") {
                    let mode_token = self.advance();
                    let mode = self.token_to_string(&mode_token);
                    let end_span = mode_token.span;
                    return Ok(Spanned::new(
                        Expr::Key {
                            root: Spanned::new(name, start_span),
                            mode: Spanned::new(mode, mode_token.span),
                        },
                        self.span_from(start_span, end_span),
                    ));
                }

                Ok(Spanned::new(Expr::Ident(name), start_span))
            }

            // Unary operators
            TokenKind::Minus => {
                self.advance();
                let operand = self.parse_expr_with_precedence(Precedence::Unary)?;
                let end_span = operand.span;
                Ok(Spanned::new(
                    Expr::Unary {
                        op: UnaryOp::Neg,
                        operand: Box::new(operand),
                    },
                    self.span_from(start_span, end_span),
                ))
            }
            TokenKind::Plus => {
                // Unary plus - just return the operand
                self.advance();
                self.parse_expr_with_precedence(Precedence::Unary)
            }
            TokenKind::Bang => {
                self.advance();
                let operand = self.parse_expr_with_precedence(Precedence::Unary)?;
                let end_span = operand.span;
                Ok(Spanned::new(
                    Expr::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(operand),
                    },
                    self.span_from(start_span, end_span),
                ))
            }
            TokenKind::AtSign => {
                self.advance();
                if let TokenKind::Ident(name) = &self.peek().kind {
                    let name = name.clone();
                    let end_token = self.advance();
                    Ok(Spanned::new(
                        Expr::AtRef(name),
                        self.span_from(start_span, end_token.span),
                    ))
                } else {
                    Err(ParseError::unexpected_token(
                        vec!["identifier".to_string()],
                        self.token_to_string(self.peek()),
                        self.peek().span,
                    ))
                }
            }
            TokenKind::Tilde => {
                self.advance();
                if let TokenKind::Ident(name) = &self.peek().kind {
                    let name = name.clone();
                    let end_token = self.advance();
                    Ok(Spanned::new(
                        Expr::ModRef(name),
                        self.span_from(start_span, end_token.span),
                    ))
                } else {
                    Err(ParseError::unexpected_token(
                        vec!["identifier".to_string()],
                        self.token_to_string(self.peek()),
                        self.peek().span,
                    ))
                }
            }

            // Grouping and compound expressions
            TokenKind::LParen => self.parse_paren_or_tuple(),
            TokenKind::LBracket => self.parse_array_or_chord(),
            TokenKind::LBrace => self.parse_block_or_object(),

            // Control flow
            TokenKind::If => self.parse_if(),
            TokenKind::Match => self.parse_match(),
            TokenKind::For => self.parse_for(),
            TokenKind::While => self.parse_while(),
            TokenKind::Fn => self.parse_lambda(),
            TokenKind::Return => {
                let tok = self.advance();
                let span = tok.span;
                // Optional return value — parse an expression unless we're at a
                // statement boundary (`;`, `}`, or EOF).
                let at_boundary = matches!(
                    self.peek().kind,
                    TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof
                );
                let value = if !at_boundary {
                    Some(Box::new(self.parse_expr()?))
                } else {
                    None
                };
                let end_span = value.as_ref().map(|v| v.span).unwrap_or(span);
                Ok(Spanned::new(Expr::Return(value), self.span_from(span, end_span)))
            }
            TokenKind::Break => {
                let tok = self.advance();
                Ok(Spanned::new(Expr::Break, tok.span))
            }
            TokenKind::Continue => {
                let tok = self.advance();
                Ok(Spanned::new(Expr::Continue, tok.span))
            }

            // Underscore (wildcard)
            TokenKind::Underscore => {
                self.advance();
                Ok(Spanned::new(Expr::Ident("_".to_string()), start_span))
            }

            // Keywords that can also be used as identifiers in expressions
            // (e.g., `drums plays beat` where `drums` refers to a drums instance)
            TokenKind::Drums => {
                self.advance();
                Ok(Spanned::new(Expr::Ident("drums".to_string()), start_span))
            }
            TokenKind::Pattern => {
                self.advance();
                Ok(Spanned::new(Expr::Ident("pattern".to_string()), start_span))
            }
            TokenKind::Layer => {
                self.advance();
                Ok(Spanned::new(Expr::Ident("layer".to_string()), start_span))
            }
            TokenKind::Out => {
                self.advance();
                Ok(Spanned::new(Expr::Ident("out".to_string()), start_span))
            }

            _ => Err(ParseError::unexpected_token(
                vec!["expression".to_string()],
                self.token_to_string(&token),
                start_span,
            )),
        }
    }

    /// Parse an infix expression.
    fn parse_infix(
        &mut self,
        left: Spanned<Expr>,
        prec: Precedence,
    ) -> Result<Spanned<Expr>, ParseError> {
        let op_token = self.advance();
        let op = token_to_binary_op(&op_token.kind).unwrap();

        let next_prec = if is_right_associative(&op_token.kind) {
            prec
        } else {
            prec.next()
        };

        let right = self.parse_expr_with_precedence(next_prec)?;
        let span = self.span_from(left.span, right.span);

        Ok(Spanned::new(
            Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
            span,
        ))
    }

    /// Parse postfix operators (call, member, index, duration suffix).
    fn parse_postfix(&mut self, left: Spanned<Expr>) -> Result<Spanned<Expr>, ParseError> {
        let token = self.peek().clone();
        let left_span = left.span;

        match token.kind {
            TokenKind::LParen => {
                let args = self.parse_call_args()?;
                let end_span = self.previous().span;
                Ok(Spanned::new(
                    Expr::Call {
                        callee: Box::new(left),
                        args,
                    },
                    self.span_from(left_span, end_span),
                ))
            }
            TokenKind::LBracket => {
                // Check if this is a named array (e.g., `mix [name: value, ...]`)
                // If so, parse as a call with the named array as argument
                if self.peek_nth(1).map(|t| matches!(&t.kind, TokenKind::Ident(_))).unwrap_or(false)
                    && self.peek_nth(2).map(|t| &t.kind) == Some(&TokenKind::Colon)
                {
                    // Parse as call with named array argument: `mix [name: value]` -> Call(mix, [Object])
                    self.advance(); // consume [
                    let array_start = self.previous().span;
                    let named_array = self.parse_named_array(array_start)?;
                    Ok(Spanned::new(
                        Expr::Call {
                            callee: Box::new(left),
                            args: vec![CallArg {
                                name: None,
                                value: named_array,
                            }],
                        },
                        self.span_from(left_span, self.previous().span),
                    ))
                } else {
                    // Regular index expression
                    self.advance();
                    let index = self.parse_expr()?;
                    let end_token = self.expect(&TokenKind::RBracket)?;
                    Ok(Spanned::new(
                        Expr::Index {
                            object: Box::new(left),
                            index: Box::new(index),
                        },
                        self.span_from(left_span, end_token.span),
                    ))
                }
            }
            TokenKind::Dot => {
                self.advance();
                let field_token = self.expect_ident()?;
                let field = Spanned::new(
                    self.token_to_string(&field_token),
                    field_token.span,
                );

                // Check for method call
                if self.check(&TokenKind::LParen) {
                    let args = self.parse_call_args()?;
                    let end_span = self.previous().span;
                    Ok(Spanned::new(
                        Expr::MethodCall {
                            receiver: Box::new(left),
                            method: field,
                            args,
                        },
                        self.span_from(left_span, end_span),
                    ))
                } else {
                    Ok(Spanned::new(
                        Expr::Member {
                            object: Box::new(left),
                            field,
                        },
                        self.span_from(left_span, field_token.span),
                    ))
                }
            }
            TokenKind::Colon => {
                // Duration suffix: `track:8bars`
                self.advance();
                let duration = self.parse_expr_with_precedence(Precedence::Postfix)?;
                let span = self.span_from(left_span, duration.span);
                Ok(Spanned::new(
                    Expr::DurationSuffix {
                        expr: Box::new(left),
                        duration: Box::new(duration),
                    },
                    span,
                ))
            }
            _ => Ok(left),
        }
    }

    /// Parse `with` modifier: `track with { pattern: alt }`
    fn parse_with(&mut self, base: Spanned<Expr>) -> Result<Spanned<Expr>, ParseError> {
        let base_span = base.span;
        self.expect(&TokenKind::With)?;
        self.expect(&TokenKind::LBrace)?;

        let mut overrides = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            // Accept identifiers and keywords that can be used as field names
            let name_token = self.expect_ident_or_field_keyword()?;
            let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
            self.expect(&TokenKind::Colon)?;
            let value = self.parse_expr()?;
            overrides.push((name, value));

            if !self.check(&TokenKind::RBrace) {
                self.expect(&TokenKind::Comma)?;
            }
        }

        let end_token = self.expect(&TokenKind::RBrace)?;
        Ok(Spanned::new(
            Expr::With {
                base: Box::new(base),
                overrides,
            },
            self.span_from(base_span, end_token.span),
        ))
    }

    /// Expect an identifier or a keyword that can be used as a field name.
    fn expect_ident_or_field_keyword(&mut self) -> Result<Token, ParseError> {
        let token = self.peek().clone();
        match &token.kind {
            TokenKind::Ident(_) |
            TokenKind::Pattern |
            TokenKind::Drums |
            TokenKind::Layer |
            TokenKind::At |
            TokenKind::Out => {
                Ok(self.advance())
            }
            _ => {
                Err(ParseError::unexpected_token(
                    vec!["identifier".to_string()],
                    self.token_to_string(&token),
                    token.span,
                ))
            }
        }
    }

    /// Parse `at` timing: `sample at beat(0)`
    fn parse_at_expr(&mut self, expr: Spanned<Expr>) -> Result<Spanned<Expr>, ParseError> {
        self.expect(&TokenKind::At)?;
        let time = self.parse_expr_with_precedence(Precedence::Postfix)?;
        let span = self.span_from(expr.span, time.span);
        Ok(Spanned::new(
            Expr::At {
                expr: Box::new(expr),
                time: Box::new(time),
            },
            span,
        ))
    }

    /// Parse function call arguments.
    fn parse_call_args(&mut self) -> Result<Vec<CallArg>, ParseError> {
        self.expect(&TokenKind::LParen)?;
        let mut args = Vec::new();

        while !self.check(&TokenKind::RParen) && !self.is_at_end() {
            let arg = self.parse_call_arg()?;
            args.push(arg);

            if !self.check(&TokenKind::RParen) {
                self.expect(&TokenKind::Comma)?;
            }
        }

        self.expect(&TokenKind::RParen)?;
        Ok(args)
    }

    /// Parse a single call argument, possibly named.
    fn parse_call_arg(&mut self) -> Result<CallArg, ParseError> {
        // Check for named argument: `name: value`
        if let TokenKind::Ident(_) = &self.peek().kind {
            if self.peek_nth(1).map(|t| &t.kind) == Some(&TokenKind::Colon) {
                let name_token = self.advance();
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                self.advance(); // consume ':'
                let value = self.parse_expr()?;
                return Ok(CallArg {
                    name: Some(name),
                    value,
                });
            }
        }

        let value = self.parse_expr()?;
        Ok(CallArg { name: None, value })
    }

    /// Parse parenthesized expression or tuple.
    fn parse_paren_or_tuple(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::LParen)?;
        let start_span = start_token.span;

        // Empty tuple
        if self.check(&TokenKind::RParen) {
            let end_token = self.advance();
            return Ok(Spanned::new(
                Expr::Tuple(Vec::new()),
                self.span_from(start_span, end_token.span),
            ));
        }

        let first = self.parse_expr()?;

        // Check for tuple
        if self.check(&TokenKind::Comma) {
            let mut elements = vec![first];
            while self.check(&TokenKind::Comma) {
                self.advance();
                if self.check(&TokenKind::RParen) {
                    break;
                }
                elements.push(self.parse_expr()?);
            }
            let end_token = self.expect(&TokenKind::RParen)?;
            return Ok(Spanned::new(
                Expr::Tuple(elements),
                self.span_from(start_span, end_token.span),
            ));
        }

        // Single parenthesized expression
        let end_token = self.expect(&TokenKind::RParen)?;
        Ok(Spanned::new(
            Expr::Paren(Box::new(first)),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse array literal, chord, or named mix array.
    /// Supports:
    /// - `[1, 2, 3]` - regular array
    /// - `[C4 E4 G4]` - chord (space-separated)
    /// - `[drum_bus: 0db, bass_bus: -1db]` - named mix array (parsed as Object)
    fn parse_array_or_chord(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::LBracket)?;
        let start_span = start_token.span;

        // Check for empty array
        if self.check(&TokenKind::RBracket) {
            let end_token = self.advance();
            return Ok(Spanned::new(
                Expr::Array(Vec::new()),
                self.span_from(start_span, end_token.span),
            ));
        }

        // Check for named mix array: `[name: value, ...]`
        // Peek ahead to see if we have `ident:` pattern
        if let TokenKind::Ident(_) = &self.peek().kind {
            if self.peek_nth(1).map(|t| &t.kind) == Some(&TokenKind::Colon) {
                return self.parse_named_array(start_span);
            }
        }

        // Regular array or chord
        let mut elements = Vec::new();
        while !self.check(&TokenKind::RBracket) && !self.is_at_end() {
            elements.push(self.parse_expr()?);

            // Allow both comma-separated and space-separated
            if self.check(&TokenKind::Comma) {
                self.advance();
            } else if !self.check(&TokenKind::RBracket) {
                // Space-separated (for chords)
                continue;
            }
        }

        let end_token = self.expect(&TokenKind::RBracket)?;
        Ok(Spanned::new(
            Expr::Array(elements),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse a named array (mix array) as an Object: `[name: value, ...]`
    fn parse_named_array(&mut self, start_span: crate::lexer::Span) -> Result<Spanned<Expr>, ParseError> {
        let mut fields = Vec::new();

        while !self.check(&TokenKind::RBracket) && !self.is_at_end() {
            let name_token = self.expect_ident()?;
            let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
            self.expect(&TokenKind::Colon)?;
            let value = self.parse_expr()?;
            fields.push((name, value));

            // Allow trailing comma
            if self.check(&TokenKind::Comma) {
                self.advance();
            }
        }

        let end_token = self.expect(&TokenKind::RBracket)?;
        Ok(Spanned::new(
            Expr::Object(fields),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse block or object literal.
    fn parse_block_or_object(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::LBrace)?;
        let start_span = start_token.span;

        // `{}` is an empty object literal, not an empty block.  An empty block
        // would evaluate to None (useless), whereas an empty object is a valid
        // starting point for building up a record with property assignment.
        if self.check(&TokenKind::RBrace) {
            let end_token = self.advance();
            return Ok(Spanned::new(
                Expr::Object(Vec::new()),
                self.span_from(start_span, end_token.span),
            ));
        }

        // Check for object: `{ ident: expr, ... }` or `{ ...spread, ... }`.
        // `at` is a keyword between a clip and its time, and a field name in
        // `{ at: 1.2, length: 0.45 }`. After `{` it can only start a field.
        if matches!(&self.peek().kind, TokenKind::Ident(_) | TokenKind::At) {
            if self.peek_nth(1).map(|t| &t.kind) == Some(&TokenKind::Colon) {
                return self.parse_object(start_span);
            }
        }
        // Spread prefix `...` always starts an object literal
        if self.check(&TokenKind::DotDotDot) {
            return self.parse_object(start_span);
        }

        // Parse as block
        self.parse_block(start_span)
    }

    /// Parse an object literal, optionally with spread: `{ ...base, key: val }`.
    ///
    /// Spread syntax desugars to `object_merge(base, {key: val, ...})`.  Multiple
    /// spreads are applied left-to-right: `{ ...a, ...b, k: v }` becomes
    /// `object_merge(object_merge(a, b), {k: v})`.  Non-spread fields after the
    /// last spread form the override object.
    fn parse_object(&mut self, start_span: crate::lexer::Span) -> Result<Spanned<Expr>, ParseError> {
        let mut spread_bases: Vec<Spanned<Expr>> = Vec::new();
        let mut fields = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            if self.check(&TokenKind::DotDotDot) {
                // Spread syntax: `...expr`
                self.advance(); // consume `...`
                let base = self.parse_expr_with_precedence(Precedence::Or)?;
                spread_bases.push(base);
            } else {
                // Regular field: `key: value`
                let name_token = self.expect_ident_or_field_keyword()?;
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                self.expect(&TokenKind::Colon)?;
                let value = self.parse_expr()?;
                fields.push((name, value));
            }

            if !self.check(&TokenKind::RBrace) {
                // Allow comma or newline separation
                if self.check(&TokenKind::Comma) {
                    self.advance();
                }
            }
        }

        let end_token = self.expect(&TokenKind::RBrace)?;
        let span = self.span_from(start_span, end_token.span);

        if spread_bases.is_empty() {
            // Plain object literal — fast path
            return Ok(Spanned::new(Expr::Object(fields), span));
        }

        // Desugar: build a chain of `object_merge(base, overrides)` calls.
        // Start with the first spread as the leftmost base.
        let mut result: Spanned<Expr> = spread_bases.remove(0);
        for extra_spread in spread_bases {
            // object_merge(result, extra_spread)
            let merge_ident = Spanned::new(Expr::Ident("object_merge".to_string()), span);
            result = Spanned::new(
                Expr::Call {
                    callee: Box::new(merge_ident),
                    args: vec![
                        CallArg { name: None, value: result },
                        CallArg { name: None, value: extra_spread },
                    ],
                },
                span,
            );
        }
        // Merge the override fields (if any) on top.
        let overrides = Spanned::new(Expr::Object(fields), span);
        let merge_ident = Spanned::new(Expr::Ident("object_merge".to_string()), span);
        Ok(Spanned::new(
            Expr::Call {
                callee: Box::new(merge_ident),
                args: vec![
                    CallArg { name: None, value: result },
                    CallArg { name: None, value: overrides },
                ],
            },
            span,
        ))
    }

    /// Parse a block expression.
    fn parse_block(&mut self, start_span: crate::lexer::Span) -> Result<Spanned<Expr>, ParseError> {
        let mut statements = Vec::new();
        let mut result = None;

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let item = self.parse_item()?;

            // Check if this is the last item (no semicolon, could be result expr)
            if self.check(&TokenKind::RBrace) {
                if let super::ast::Item::Expr(expr) = item.node {
                    result = Some(Box::new(expr));
                } else {
                    statements.push(item);
                }
            } else {
                statements.push(item);
                // Consume optional semicolon
                if self.check(&TokenKind::Semi) {
                    self.advance();
                }
            }
        }

        let end_token = self.expect(&TokenKind::RBrace)?;
        Ok(Spanned::new(
            Expr::Block { statements, result },
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse an if expression.
    fn parse_if(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::If)?;
        let start_span = start_token.span;

        let condition = self.parse_expr()?;
        let then_branch = self.parse_block_expr()?;

        let else_branch = if self.check(&TokenKind::Else) {
            self.advance();
            if self.check(&TokenKind::If) {
                Some(Box::new(self.parse_if()?))
            } else {
                Some(Box::new(self.parse_block_expr()?))
            }
        } else {
            None
        };

        let end_span = else_branch
            .as_ref()
            .map(|e| e.span)
            .unwrap_or(then_branch.span);

        Ok(Spanned::new(
            Expr::If {
                condition: Box::new(condition),
                then_branch: Box::new(then_branch),
                else_branch,
            },
            self.span_from(start_span, end_span),
        ))
    }

    /// Parse a match expression.
    fn parse_match(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::Match)?;
        let start_span = start_token.span;

        let scrutinee = self.parse_expr()?;
        self.expect(&TokenKind::LBrace)?;

        let mut arms = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let arm = self.parse_match_arm()?;
            arms.push(arm);
            // Optional comma separator between arms (both styles are valid).
            if self.check(&TokenKind::Comma) {
                self.advance();
            }
        }

        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Expr::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse a match arm.
    fn parse_match_arm(&mut self) -> Result<MatchArm, ParseError> {
        let first = self.parse_pattern()?;

        // Or-patterns: `1 | 2 | 3 -> body`
        let pattern = if self.check(&TokenKind::Pipe) {
            let start_span = first.span;
            let mut alts = vec![first];
            while self.check(&TokenKind::Pipe) {
                self.advance();
                alts.push(self.parse_pattern()?);
            }
            let end_span = alts.last().unwrap().span;
            Spanned::new(Pattern::Or(alts), self.span_from(start_span, end_span))
        } else {
            first
        };

        let guard = if self.check(&TokenKind::If) {
            self.advance();
            // Parse the guard with a minimum precedence above Arrow so that
            // `->` terminates the guard rather than being consumed as the
            // signal-routing infix operator.  Without this, `n if n > 5 -> body`
            // is parsed as `n if (n > 5 -> body)` and the subsequent
            // `expect(Arrow)` fails.
            Some(self.parse_expr_with_precedence(Precedence::Sequence)?)
        } else {
            None
        };

        self.expect(&TokenKind::Arrow)?;
        let body = self.parse_expr()?;

        Ok(MatchArm {
            pattern,
            guard,
            body,
        })
    }

    /// Parse a pattern.
    pub fn parse_pattern(&mut self) -> Result<Spanned<Pattern>, ParseError> {
        let token = self.peek().clone();
        let start_span = token.span;

        match &token.kind {
            TokenKind::Underscore => {
                self.advance();
                Ok(Spanned::new(Pattern::Wildcard, start_span))
            }
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.advance();

                // Check for constructor pattern
                if self.check(&TokenKind::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    while !self.check(&TokenKind::RParen) && !self.is_at_end() {
                        args.push(self.parse_pattern()?);
                        if !self.check(&TokenKind::RParen) {
                            self.expect(&TokenKind::Comma)?;
                        }
                    }
                    let end_token = self.expect(&TokenKind::RParen)?;
                    return Ok(Spanned::new(
                        Pattern::Constructor {
                            name: Spanned::new(name, start_span),
                            args,
                        },
                        self.span_from(start_span, end_token.span),
                    ));
                }

                Ok(Spanned::new(Pattern::Ident(name), start_span))
            }
            TokenKind::Integer(_) | TokenKind::Float(_) | TokenKind::String(_) => {
                let expr = self.parse_prefix()?;
                Ok(Spanned::new(
                    Pattern::Literal(Box::new(expr.node)),
                    expr.span,
                ))
            }
            TokenKind::LParen => {
                self.advance();
                let mut elements = Vec::new();
                while !self.check(&TokenKind::RParen) && !self.is_at_end() {
                    elements.push(self.parse_pattern()?);
                    if !self.check(&TokenKind::RParen) {
                        self.expect(&TokenKind::Comma)?;
                    }
                }
                let end_token = self.expect(&TokenKind::RParen)?;
                Ok(Spanned::new(
                    Pattern::Tuple(elements),
                    self.span_from(start_span, end_token.span),
                ))
            }
            TokenKind::LBracket => {
                self.advance();
                let mut elements = Vec::new();
                while !self.check(&TokenKind::RBracket) && !self.is_at_end() {
                    elements.push(self.parse_pattern()?);
                    if !self.check(&TokenKind::RBracket) {
                        self.expect(&TokenKind::Comma)?;
                    }
                }
                let end_token = self.expect(&TokenKind::RBracket)?;
                Ok(Spanned::new(
                    Pattern::Array(elements),
                    self.span_from(start_span, end_token.span),
                ))
            }
            _ => Err(ParseError::unexpected_token(
                vec!["pattern".to_string()],
                self.token_to_string(&token),
                start_span,
            )),
        }
    }

    /// Parse a for loop.
    fn parse_for(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::For)?;
        let start_span = start_token.span;

        // Accept `_` (wildcard) or a regular identifier as the loop variable.
        let binding_token = if self.check(&TokenKind::Underscore) {
            self.advance()
        } else {
            self.expect_ident()?
        };
        let binding = Spanned::new(self.token_to_string(&binding_token), binding_token.span);

        self.expect(&TokenKind::In)?;
        let iterable = self.parse_expr()?;
        let body = self.parse_block_expr()?;
        let body_span = body.span;

        Ok(Spanned::new(
            Expr::For {
                binding,
                iterable: Box::new(iterable),
                body: Box::new(body),
            },
            self.span_from(start_span, body_span),
        ))
    }

    /// Parse a while loop.
    fn parse_while(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::While)?;
        let start_span = start_token.span;

        let condition = self.parse_expr()?;
        let body = self.parse_block_expr()?;
        let body_span = body.span;

        Ok(Spanned::new(
            Expr::While {
                condition: Box::new(condition),
                body: Box::new(body),
            },
            self.span_from(start_span, body_span),
        ))
    }

    /// Parse a lambda/anonymous function.
    fn parse_lambda(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.expect(&TokenKind::Fn)?;
        let start_span = start_token.span;

        let params = self.parse_params()?;
        let body = self.parse_block_expr()?;
        let body_span = body.span;

        Ok(Spanned::new(
            Expr::Lambda {
                params,
                body: Box::new(body),
            },
            self.span_from(start_span, body_span),
        ))
    }

    /// Parse a block expression (requires braces).
    fn parse_block_expr(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_span = self.peek().span;
        self.expect(&TokenKind::LBrace)?;
        self.parse_block(start_span)
    }

    /// Parse a line envelope.
    fn parse_line(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.advance(); // consume 'line'
        let start_span = start_token.span;

        self.expect(&TokenKind::LBrace)?;
        let points = self.parse_envelope_points()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Expr::Line { points },
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse a drum kit: `kit { C2: pad("Kick", kick()), D2: snare(), }`.
    /// Entries are separated by commas, and a comma may follow the last one.
    fn parse_kit(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_span = self.advance().span; // consume 'kit'
        self.expect(&TokenKind::LBrace)?;
        let mut pads = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            // The pitch stops before the colon, so `C2:` is not read as a
            // note with a length.
            let pitch = self.parse_prefix()?;
            self.expect(&TokenKind::Colon)?;
            let pad = self.parse_expr()?;
            pads.push((pitch, pad));
            if !self.check(&TokenKind::RBrace) {
                self.expect(&TokenKind::Comma)?;
            }
        }
        let end_token = self.expect(&TokenKind::RBrace)?;
        Ok(Spanned::new(Expr::Kit { pads }, self.span_from(start_span, end_token.span)))
    }

    /// Parse a curve envelope.
    fn parse_curve(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_token = self.advance(); // consume 'curve'
        let start_span = start_token.span;

        self.expect(&TokenKind::LParen)?;
        let easing = self.parse_expr()?;
        self.expect(&TokenKind::RParen)?;

        self.expect(&TokenKind::LBrace)?;
        let points = self.parse_envelope_points()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Expr::Curve {
                easing: Box::new(easing),
                points,
            },
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse envelope points.
    fn parse_envelope_points(
        &mut self,
    ) -> Result<Vec<(Spanned<Expr>, Spanned<Expr>)>, ParseError> {
        let mut points = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            // Parse time without allowing duration suffix (colon)
            let time = self.parse_envelope_time()?;
            self.expect(&TokenKind::Colon)?;
            // Parse value - allow full expressions but stop at comma
            let value = self.parse_envelope_value()?;
            points.push((time, value));

            if !self.check(&TokenKind::RBrace) {
                self.expect(&TokenKind::Comma)?;
            }
        }

        Ok(points)
    }

    /// Parse envelope time (limited expression that stops at colon).
    fn parse_envelope_time(&mut self) -> Result<Spanned<Expr>, ParseError> {
        // Parse prefix only - no postfix operators (including colon for duration suffix)
        self.parse_prefix()
    }

    /// Parse envelope value (expression that stops at comma).
    fn parse_envelope_value(&mut self) -> Result<Spanned<Expr>, ParseError> {
        // Full expression parsing is fine, comma isn't an operator
        self.parse_expr()
    }

    /// Parse function parameters.
    pub fn parse_params(&mut self) -> Result<Vec<Param>, ParseError> {
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();

        while !self.check(&TokenKind::RParen) && !self.is_at_end() {
            let param = self.parse_param()?;
            let is_variadic = param.variadic;
            params.push(param);

            if is_variadic {
                // Variadic must be the last parameter; stop parsing after it
                break;
            }

            if !self.check(&TokenKind::RParen) {
                self.expect(&TokenKind::Comma)?;
            }
        }

        self.expect(&TokenKind::RParen)?;
        Ok(params)
    }

    /// Parse a single parameter.
    pub fn parse_param(&mut self) -> Result<Param, ParseError> {
        // Check for variadic prefix `...`
        let variadic = if self.check(&TokenKind::DotDotDot) {
            self.advance();
            true
        } else {
            false
        };

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        let ty = if self.check(&TokenKind::Colon) {
            self.advance();
            Some(self.parse_type()?)
        } else {
            None
        };

        let default = if !variadic && self.check(&TokenKind::Eq) {
            self.advance();
            Some(self.parse_expr()?)
        } else {
            None
        };

        Ok(Param { name, ty, default, variadic })
    }

    /// Parse a type expression.
    pub fn parse_type(&mut self) -> Result<Spanned<TypeExpr>, ParseError> {
        let start_span = self.peek().span;

        // Check for string literal type
        if let TokenKind::String(s) = &self.peek().kind {
            let s = s.clone();
            self.advance();
            let mut types = vec![Spanned::new(TypeExpr::Literal(s), start_span)];

            while self.check(&TokenKind::Pipe) {
                self.advance();
                if let TokenKind::String(s) = &self.peek().kind {
                    let s = s.clone();
                    let span = self.peek().span;
                    self.advance();
                    types.push(Spanned::new(TypeExpr::Literal(s), span));
                } else {
                    break;
                }
            }

            if types.len() == 1 {
                return Ok(types.remove(0));
            }
            let end_span = types.last().unwrap().span;
            return Ok(Spanned::new(
                TypeExpr::Union(types),
                self.span_from(start_span, end_span),
            ));
        }

        // Check for range constraint, e.g. `0.0..1.0` or `20hz..18khz`.
        //
        // A leading `-` allows negative bounds (`-24db..6db`). Note that
        // `parse_expr` treats `..` as a binary range operator, so a complete
        // range arrives here folded into a single `Binary { op: Range, .. }`
        // expression rather than as two literals separated by a `..` token.
        if matches!(
            self.peek().kind,
            TokenKind::Integer(_)
                | TokenKind::Float(_)
                | TokenKind::Minus
                | TokenKind::Frequency { .. }
                | TokenKind::Duration { .. }
                | TokenKind::Decibel(_)
        ) {
            let start_expr = self.parse_expr()?;
            if let Expr::Binary {
                op: BinaryOp::Range | BinaryOp::RangeInclusive,
                left,
                right,
            } = start_expr.node
            {
                let span = self.span_from(start_span, self.previous().span);
                return Ok(Spanned::new(
                    TypeExpr::Range { start: left, end: right },
                    span,
                ));
            }
            // Fallback for a bare `literal .. literal` that did not fold into a
            // binary range (kept for robustness against precedence changes).
            if self.check(&TokenKind::DotDot) {
                self.advance();
                let end_expr = self.parse_expr()?;
                let span = self.span_from(start_span, end_expr.span);
                return Ok(Spanned::new(
                    TypeExpr::Range {
                        start: Box::new(start_expr),
                        end: Box::new(end_expr),
                    },
                    span,
                ));
            }
        }

        // Named type
        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        // Check for type arguments
        let args = if self.check(&TokenKind::Lt) {
            self.advance();
            let mut args = Vec::new();
            while !self.check(&TokenKind::Gt) && !self.is_at_end() {
                args.push(self.parse_type()?);
                if !self.check(&TokenKind::Gt) {
                    self.expect(&TokenKind::Comma)?;
                }
            }
            self.expect(&TokenKind::Gt)?;
            args
        } else {
            Vec::new()
        };

        let end_span = self.previous().span;
        Ok(Spanned::new(
            TypeExpr::Named { name, args },
            self.span_from(start_span, end_span),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse_expr(source: &str) -> Result<Spanned<Expr>, ParseError> {
        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize();
        let mut parser = Parser::new(tokens);
        parser.parse_expr()
    }

    #[test]
    fn test_integer() {
        let expr = parse_expr("42").unwrap();
        assert!(matches!(expr.node, Expr::Integer(42)));
    }

    #[test]
    fn test_binary_add() {
        let expr = parse_expr("1 + 2").unwrap();
        assert!(matches!(expr.node, Expr::Binary { op: BinaryOp::Add, .. }));
    }

    #[test]
    fn test_precedence() {
        let expr = parse_expr("1 + 2 * 3").unwrap();
        if let Expr::Binary { op, left, right } = expr.node {
            assert_eq!(op, BinaryOp::Add);
            assert!(matches!(left.node, Expr::Integer(1)));
            assert!(matches!(right.node, Expr::Binary { op: BinaryOp::Mul, .. }));
        } else {
            panic!("expected binary expression");
        }
    }

    #[test]
    fn test_right_assoc_power() {
        let expr = parse_expr("2 ^ 3 ^ 4").unwrap();
        if let Expr::Binary { op, left, right } = expr.node {
            assert_eq!(op, BinaryOp::Pow);
            assert!(matches!(left.node, Expr::Integer(2)));
            assert!(matches!(right.node, Expr::Binary { op: BinaryOp::Pow, .. }));
        } else {
            panic!("expected binary expression");
        }
    }

    #[test]
    fn test_arrow_chain() {
        let expr = parse_expr("a -> b -> c").unwrap();
        if let Expr::Binary { op, left, .. } = expr.node {
            assert_eq!(op, BinaryOp::Arrow);
            assert!(matches!(left.node, Expr::Binary { op: BinaryOp::Arrow, .. }));
        } else {
            panic!("expected binary expression");
        }
    }

    #[test]
    fn test_function_call() {
        let expr = parse_expr("foo(1, 2)").unwrap();
        assert!(matches!(expr.node, Expr::Call { .. }));
    }

    #[test]
    fn test_named_args() {
        let expr = parse_expr("foo(a: 1, b: 2)").unwrap();
        if let Expr::Call { args, .. } = expr.node {
            assert!(args[0].name.is_some());
            assert!(args[1].name.is_some());
        } else {
            panic!("expected call");
        }
    }

    #[test]
    fn test_member_access() {
        let expr = parse_expr("a.b.c").unwrap();
        assert!(matches!(expr.node, Expr::Member { .. }));
    }

    #[test]
    fn test_array() {
        let expr = parse_expr("[1, 2, 3]").unwrap();
        if let Expr::Array(elements) = expr.node {
            assert_eq!(elements.len(), 3);
        } else {
            panic!("expected array");
        }
    }

    #[test]
    fn test_pitch_literal() {
        let expr = parse_expr("C4").unwrap();
        assert!(matches!(expr.node, Expr::Pitch { .. }));
    }

    #[test]
    fn test_duration_suffix() {
        let expr = parse_expr("my_track:8bars").unwrap();
        assert!(matches!(expr.node, Expr::DurationSuffix { .. }));
    }

    #[test]
    fn test_unary_neg() {
        let expr = parse_expr("-42").unwrap();
        assert!(matches!(expr.node, Expr::Unary { op: UnaryOp::Neg, .. }));
    }

    #[test]
    fn test_at_ref() {
        let expr = parse_expr("@pitch").unwrap();
        assert!(matches!(expr.node, Expr::AtRef(ref s) if s == "pitch"));
    }

    #[test]
    fn test_mod_ref() {
        let expr = parse_expr("~lfo").unwrap();
        assert!(matches!(expr.node, Expr::ModRef(ref s) if s == "lfo"));
    }
}
