//! The vocal score grammar lowers to ordinary immutable values. Native
//! expressions retain their source spans and run through the usual compiler.

use std::collections::HashSet;

use super::ast::{BinaryOp, ConstDecl, Expr, Field, Item, Param, Spanned, UnaryOp};
use super::{ParseError, Parser, Span, TokenKind};
use crate::lexer::LexError;

pub(crate) const PHRASE: &str = "\0phrase";
pub(crate) const GESTURE: &str = "\0gesture";
pub(crate) const BASE: &str = "\0base";

type Expression = Spanned<Expr>;
type Result<T> = std::result::Result<T, ParseError>;

#[derive(Clone, Copy)]
enum Anchors {
    Phrase,
    Row,
    Gesture,
}

impl Parser<'_> {
    pub(super) fn at_vocal_declaration(&self, word: &str) -> bool {
        if !matches!(word, "phrase" | "gesture")
            || !matches!(
                self.peek_nth(1).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            )
        {
            return false;
        }
        match self.peek_nth(2).map(|token| &token.kind) {
            Some(TokenKind::LBrace) => true,
            Some(TokenKind::LParen) => word == "gesture",
            Some(TokenKind::Ident(qualifier)) => word == "gesture" && qualifier == "smooth",
            _ => false,
        }
    }

    pub(super) fn parse_vocal_declaration(&mut self, gesture: bool) -> Result<Spanned<Item>> {
        let start = self.advance().span;
        let name = self.vocal_name()?;
        let value = if gesture {
            self.vocal_gesture(start)?
        } else {
            self.vocal_phrase(start)?
        };
        let span = value.span;
        Ok(Spanned::new(Item::Const(ConstDecl { name, value }), span))
    }

    fn vocal_phrase(&mut self, start: Span) -> Result<Expression> {
        self.expect(&TokenKind::LBrace)?;
        let mut rows = Vec::new();
        let mut movements = Vec::new();
        let mut pronounced = false;
        let mut labels = HashSet::new();
        self.vocal_entries(|parser| {
            let start = parser.peek().span;
            let label = if parser.vocal_row_label() {
                parser.advance();
                let label = parser.vocal_name()?;
                if !labels.insert(label.node.clone()) {
                    return Err(ParseError::custom(
                        format!("the row label @{} is already declared", label.node),
                        label.span,
                    ));
                }
                Some(label)
            } else {
                None
            };

            if label.is_some()
                || matches!(
                    parser.peek().kind,
                    TokenKind::String(_)
                        | TokenKind::Ipa(_)
                        | TokenKind::Error(LexError::UnterminatedIpa)
                )
                || parser.check_ident("rest")
                || parser.check_ident("inhale")
            {
                let row = if parser.check_ident("rest") || parser.check_ident("inhale") {
                    parser.vocal_pause(label, start)?
                } else {
                    pronounced = true;
                    parser.vocal_row(label, rows.len(), &mut movements, start)?
                };
                rows.push(row);
            } else {
                movements.push(parser.vocal_movement(Anchors::Phrase, None)?);
            }
            Ok(())
        })?;
        let span = self.span_from(start, self.previous().span);
        if !pronounced {
            return Err(ParseError::custom(
                "a phrase needs at least one IPA pronunciation",
                span,
            ));
        }
        Ok(object(
            vec![
                field(PHRASE, array(rows, span)),
                field("movements", array(movements, span)),
            ],
            span,
        ))
    }

    fn vocal_row_label(&self) -> bool {
        self.check(&TokenKind::AtSign)
            && match self.peek_nth(2).map(|token| &token.kind) {
                Some(TokenKind::String(_) | TokenKind::Ipa(_)) => true,
                Some(TokenKind::Error(LexError::UnterminatedIpa)) => true,
                Some(TokenKind::Ident(word)) => matches!(word.as_str(), "rest" | "inhale"),
                _ => false,
            }
    }

    fn vocal_row(
        &mut self,
        label: Option<Spanned<String>>,
        row: usize,
        movements: &mut Vec<Expression>,
        start: Span,
    ) -> Result<Expression> {
        let mut fields = Vec::new();
        if let Some(label) = label {
            fields.push(field("label", as_string(label)));
        }
        let captioned = matches!(self.peek().kind, TokenKind::String(_));
        if captioned {
            fields.push(field("caption", self.parse_prefix()?));
        }
        let line = start.start.line;
        let token = self.peek().clone();
        match token.kind {
            TokenKind::Ipa(ipa) if self.on_line(line) => {
                self.advance();
                if ipa.trim().is_empty() {
                    return Err(ParseError::custom(
                        "an IPA pronunciation cannot be empty",
                        token.span,
                    ));
                }
                fields.push(field("ipa", string(ipa, token.span)));
            }
            TokenKind::Error(LexError::UnterminatedIpa) if self.on_line(line) => {
                return Err(ParseError::custom(
                    "close the IPA pronunciation with / on the same line",
                    token.span,
                ));
            }
            // A caption on its own is read as English.
            _ if captioned => {}
            _ => {
                return Err(ParseError::custom(
                    "write a lyric such as \"me\" or its sounds such as /mi/",
                    token.span,
                ));
            }
        }

        if self.on_line(line) && self.check(&TokenKind::Colon) {
            self.advance();
            fields.push(field("length", self.vocal_duration(false)?));
            self.finished_row_header(start)?;
        } else {
            let mut pitches = Vec::new();
            let mut lengths = Vec::new();
            let mut labels = Vec::new();
            let mut named = HashSet::new();
            while self.on_line(line) && self.at_vocal_note() {
                if self.check(&TokenKind::AtSign) {
                    self.advance();
                    let label = self.vocal_name()?;
                    if is_boundary(&label.node) || !named.insert(label.node.clone()) {
                        return Err(ParseError::custom(
                            format!(
                                "@{} is a reserved boundary or duplicate note label",
                                label.node
                            ),
                            label.span,
                        ));
                    }
                    labels.push(field(&label.node, integer(pitches.len(), label.span)));
                }
                if !matches!(
                    self.peek().kind,
                    TokenKind::Pitch { .. } | TokenKind::Frequency { .. } | TokenKind::LParen
                ) {
                    return Err(self.vocal_expected("a note needs a pitch such as A3"));
                }
                pitches.push(if self.check(&TokenKind::LParen) {
                    self.vocal_computed()?
                } else {
                    self.parse_prefix()?
                });
                self.expect(&TokenKind::Colon)?;
                lengths.push(self.vocal_duration(true)?);
                self.finished_row_header(start)?;
            }
            if !pitches.is_empty() {
                let timing = self.span_from(pitches[0].span, lengths[lengths.len() - 1].span);
                fields.push(field("pitch", array(pitches, timing)));
                fields.push(field("length", array(lengths, timing)));
                fields.push(field("labels", object(labels, timing)));
            }
        }
        if self.on_line(line) && self.check(&TokenKind::LBracket) {
            let shortcut = self.advance().span;
            let usage = self.vocal_use()?;
            self.expect(&TokenKind::RBracket)?;
            self.finished_row_header(start)?;
            let span = self.span_from(shortcut, self.previous().span);
            movements.push(movement(
                span,
                Some((row, true)),
                point("vowel", span),
                point("coda", span),
                field("use", usage),
            ));
        }
        if self.on_line(line) && self.check(&TokenKind::LBrace) {
            self.vocal_row_block(row, &mut fields, movements)?;
        }
        let span = self.span_from(start, self.previous().span);
        fields.push(field("source", location(span)));
        Ok(object(fields, span))
    }

    fn at_vocal_note(&self) -> bool {
        let start = if self.check(&TokenKind::AtSign) { 2 } else { 0 };
        matches!(
            self.peek_nth(start).map(|token| &token.kind),
            Some(TokenKind::Pitch { .. } | TokenKind::Frequency { .. } | TokenKind::LParen)
        )
    }

    fn vocal_pause(&mut self, label: Option<Spanned<String>>, start: Span) -> Result<Expression> {
        let pause = self.vocal_name()?;
        let length = self.vocal_duration(false)?;
        self.finished_row_header(start)?;
        let mut fields = vec![field(&pause.node, length)];
        if let Some(label) = label {
            fields.push(field("label", as_string(label)));
        }
        if pause.node == "inhale"
            && self.on_line(start.start.line)
            && self.check(&TokenKind::LBrace)
        {
            fields.extend(self.vocal_settings(&["gain"])?);
        }
        let span = self.span_from(start, self.previous().span);
        fields.push(field("source", location(span)));
        Ok(object(fields, span))
    }

    fn vocal_row_block(
        &mut self,
        row: usize,
        fields: &mut Vec<Field>,
        movements: &mut Vec<Expression>,
    ) -> Result<()> {
        let start = self.expect(&TokenKind::LBrace)?.span;
        let mut lanes = Vec::new();
        let mut edits = Vec::new();
        let mut names = HashSet::new();
        self.vocal_entries(|parser| {
            if parser.check_ident("phone")
                && matches!(
                    parser.peek_nth(4).map(|token| &token.kind),
                    Some(TokenKind::LBrace)
                )
            {
                let start = parser.peek().span;
                let selector = parser.vocal_phone()?;
                let mut edit = parser.vocal_settings(&[
                    "length",
                    "offglide",
                    "gain",
                    "bend",
                    "breath",
                    "roughness",
                ])?;
                edit.push(field("selector", selector));
                let span = parser.span_from(start, parser.previous().span);
                edit.push(field("source", location(span)));
                edits.push(object(edit, span));
            } else if parser.vocal_assignment_follows() && parser.vocal_span_shorthand().is_none() {
                let name = parser.vocal_name()?;
                unique_field(&mut names, &name)?;
                if matches!(
                    name.node.as_str(),
                    "mode" | "consonant_lead" | "glide" | "emphasis"
                ) {
                    parser.expect(&TokenKind::Colon)?;
                    fields.push((name, parser.vocal_scalar(false)?));
                } else {
                    lanes.push(parser.vocal_lane(name, true)?);
                }
            } else {
                movements.push(parser.vocal_movement(Anchors::Row, Some(row))?);
            }
            Ok(())
        })?;
        let span = self.span_from(start, self.previous().span);
        if !edits.is_empty() {
            fields.push(field("phones", array(edits, span)));
        }
        if !lanes.is_empty() {
            movements.push(movement(
                span,
                Some((row, false)),
                point("start", span),
                point("end", span),
                field(
                    "shape",
                    object(vec![field("lanes", array(lanes, span))], span),
                ),
            ));
        }
        Ok(())
    }

    fn vocal_settings(&mut self, allowed: &[&str]) -> Result<Vec<Field>> {
        self.expect(&TokenKind::LBrace)?;
        let mut seen = HashSet::new();
        let mut fields = Vec::new();
        self.vocal_entries(|parser| {
            let name = parser.vocal_name()?;
            if !allowed.contains(&name.node.as_str()) {
                return Err(ParseError::custom(
                    format!("this block accepts {}", allowed.join(", ")),
                    name.span,
                ));
            }
            unique_field(&mut seen, &name)?;
            parser.expect(&TokenKind::Colon)?;
            fields.push((name, parser.vocal_scalar(false)?));
            Ok(())
        })?;
        Ok(fields)
    }

    fn vocal_gesture(&mut self, start: Span) -> Result<Expression> {
        let mut params = Vec::new();
        let mut defaults = Vec::new();
        let mut names = HashSet::new();
        if self.check(&TokenKind::LParen) {
            self.advance();
            while !self.check(&TokenKind::RParen) {
                let name = self.vocal_name()?;
                unique_field(&mut names, &name)?;
                if name.node == "base" {
                    return Err(ParseError::custom(
                        "base is reserved for the inherited value",
                        name.span,
                    ));
                }
                self.expect(&TokenKind::Eq)?;
                let default = self.vocal_scalar(false)?;
                defaults.push(object(
                    vec![
                        field("name", as_string(name.clone())),
                        field("value", default),
                    ],
                    name.span,
                ));
                params.push(Param {
                    name,
                    ty: None,
                    default: None,
                    variadic: false,
                });
                if !self.check(&TokenKind::Comma) {
                    break;
                }
                self.advance();
            }
            self.expect(&TokenKind::RParen)?;
        }
        let smooth = self.vocal_smooth();
        let shape = self.vocal_shape(Anchors::Gesture, smooth)?;
        let span = self.span_from(start, shape.span);
        let definition = Spanned::new(
            Expr::Lambda {
                params,
                body: Box::new(shape),
            },
            span,
        );
        Ok(object(
            vec![
                field(GESTURE, definition),
                field("defaults", array(defaults, span)),
            ],
            span,
        ))
    }

    fn vocal_movement(&mut self, anchors: Anchors, row: Option<usize>) -> Result<Expression> {
        let start = self.peek().span;
        let (left, right) = if let Some((left, right)) = self.vocal_span_shorthand() {
            if row.is_none() {
                return Err(
                    self.vocal_expected("use a row label to select this span at phrase level")
                );
            }
            let span = self.advance().span;
            (point(left, span), point(right, span))
        } else {
            let left = self.vocal_point(anchors)?;
            self.expect(&TokenKind::DotDot)?;
            (left, self.vocal_point(anchors)?)
        };
        let body = if self.check(&TokenKind::Colon) {
            self.advance();
            field("use", self.vocal_use()?)
        } else {
            let smooth = self.vocal_smooth();
            field("shape", self.vocal_shape(anchors, smooth)?)
        };
        let span = self.span_from(start, self.previous().span);
        Ok(movement(
            span,
            row.map(|row| (row, true)),
            left,
            right,
            body,
        ))
    }

    fn vocal_span_shorthand(&self) -> Option<(&'static str, &'static str)> {
        let TokenKind::Ident(word) = &self.peek().kind else {
            return None;
        };
        match word.as_str() {
            "onset" => Some(("start", "vowel")),
            "nucleus" => Some(("vowel", "coda")),
            "tail" => Some(("coda", "end")),
            _ => None,
        }
    }

    fn vocal_smooth(&mut self) -> bool {
        if self.check_ident("smooth") {
            self.advance();
            true
        } else {
            false
        }
    }

    fn vocal_shape(&mut self, anchors: Anchors, smooth: bool) -> Result<Expression> {
        let start = self.expect(&TokenKind::LBrace)?.span;
        if self.check(&TokenKind::RBrace) {
            return Err(self.vocal_expected("a movement needs at least one lane or keyframe"));
        }
        let frames =
            self.check(&TokenKind::At) || matches!(self.peek().kind, TokenKind::PercentOf(_));
        let mut entries = Vec::new();
        let mut names = HashSet::new();
        self.vocal_entries(|parser| {
            let entry = if frames {
                parser.vocal_frame(anchors)?
            } else {
                let name = parser.vocal_name()?;
                unique_field(&mut names, &name)?;
                parser.vocal_lane(name, true)?
            };
            entries.push(entry);
            Ok(())
        })?;
        let span = self.span_from(start, self.previous().span);
        let key = if frames { "frames" } else { "lanes" };
        Ok(object(
            vec![
                field(key, array(entries, span)),
                field("smooth", boolean(smooth, span)),
            ],
            span,
        ))
    }

    fn vocal_frame(&mut self, anchors: Anchors) -> Result<Expression> {
        let token = self.advance();
        let position = match token.kind {
            TokenKind::PercentOf(percent) => field(
                "fraction",
                Spanned::new(Expr::Float(percent / 100.0), token.span),
            ),
            TokenKind::At => field("at", self.vocal_point(anchors)?),
            _ => {
                return Err(ParseError::custom(
                    "keyframes start with a percentage or at followed by an anchor",
                    token.span,
                ));
            }
        };
        self.expect(&TokenKind::LBrace)?;
        let mut assignments = Vec::new();
        let mut names = HashSet::new();
        self.vocal_entries(|parser| {
            let name = parser.vocal_name()?;
            unique_field(&mut names, &name)?;
            assignments.push(parser.vocal_lane(name, false)?);
            Ok(())
        })?;
        let span = self.span_from(token.span, self.previous().span);
        if assignments.is_empty() {
            return Err(ParseError::custom(
                "a keyframe needs at least one control",
                span,
            ));
        }
        Ok(object(
            vec![position, field("fields", array(assignments, span))],
            span,
        ))
    }

    fn vocal_lane(&mut self, name: Spanned<String>, arrows: bool) -> Result<Expression> {
        let relative = if self.check(&TokenKind::PlusEq) {
            self.advance();
            true
        } else {
            self.expect(&TokenKind::Colon)?;
            false
        };
        let mut values = vec![self.vocal_scalar(true)?];
        while arrows && self.check(&TokenKind::Arrow) {
            self.advance();
            values.push(self.vocal_scalar(true)?);
        }
        let span = self.span_from(name.span, self.previous().span);
        Ok(object(
            vec![
                field("control", as_string(name)),
                field("relative", boolean(relative, span)),
                field("values", array(values, span)),
            ],
            span,
        ))
    }

    fn vocal_point(&mut self, anchors: Anchors) -> Result<Expression> {
        let start = self.peek().span;
        let mut row = None;
        let mut note = None;
        let mut qualified = false;
        if self.check(&TokenKind::AtSign) {
            self.advance();
            let label = self.vocal_name()?;
            match anchors {
                Anchors::Phrase => {
                    self.expect(&TokenKind::Dot)?;
                    row = Some(label);
                    qualified = true;
                }
                Anchors::Row => note = Some(label),
                Anchors::Gesture => {
                    return Err(ParseError::custom(
                        "a gesture can use only start and end anchors",
                        start,
                    ));
                }
            }
        }
        let mut fields = Vec::new();
        if let Some(label) = row {
            fields.push(field("row", as_string(label)));
        }
        if let Some(label) = note {
            fields.push(field("anchor", string("named_note", label.span)));
            fields.push(field("value", as_string(label)));
        } else {
            let name = self.vocal_name()?;
            let local = matches!(anchors, Anchors::Row) || qualified;
            let anchor = match name.node.as_str() {
                "start" => "start",
                "end" => "end",
                "beat" if local => "beat",
                "vowel" if local => "vowel",
                "offglide" if local => "offglide",
                "coda" if local => "coda",
                "note" if local && self.check(&TokenKind::LParen) => {
                    self.advance();
                    fields.push(field("value", self.vocal_index()?));
                    self.expect(&TokenKind::RParen)?;
                    "note"
                }
                "phone" if local && self.check(&TokenKind::LParen) => {
                    fields.push(field("value", self.vocal_phone_selector()?));
                    self.expect(&TokenKind::Dot)?;
                    let edge = self.vocal_name()?;
                    match edge.node.as_str() {
                        "start" => "phone_start",
                        "end" => "phone_end",
                        _ => {
                            return Err(ParseError::custom(
                                "a phone point ends in .start or .end",
                                edge.span,
                            ));
                        }
                    }
                }
                _ if qualified => {
                    fields.push(field("value", as_string(name.clone())));
                    "named_note"
                }
                _ => {
                    return Err(ParseError::custom(
                        format!("unknown anchor {}", name.node),
                        name.span,
                    ));
                }
            };
            fields.push(field("anchor", string(anchor, name.span)));
        }
        let minus = self.check(&TokenKind::Minus);
        if minus || self.check(&TokenKind::Plus) {
            self.advance();
            fields.push(field("offset", self.vocal_duration(false)?));
            fields.push(field("minus", boolean(minus, start)));
        }
        let span = self.span_from(start, self.previous().span);
        fields.push(field("source", location(span)));
        Ok(object(fields, span))
    }

    fn vocal_phone(&mut self) -> Result<Expression> {
        self.expect_ident_str("phone")?;
        self.vocal_phone_selector()
    }

    fn vocal_phone_selector(&mut self) -> Result<Expression> {
        self.expect(&TokenKind::LParen)?;
        let selector = if matches!(self.peek().kind, TokenKind::String(_)) {
            self.parse_prefix()?
        } else {
            self.vocal_index()?
        };
        self.expect(&TokenKind::RParen)?;
        Ok(selector)
    }

    fn vocal_use(&mut self) -> Result<Expression> {
        let name = self.vocal_name()?;
        let start = name.span;
        // Defer the lookup so a phrase can name a gesture declared later.
        let definition = Expr::Lambda {
            params: Vec::new(),
            body: Box::new(Spanned::new(Expr::Ident(name.node.clone()), name.span)),
        };
        let mut fields = vec![
            field("name", as_string(name)),
            field("definition", Spanned::new(definition, start)),
        ];
        let mut params = Vec::new();
        if self.check(&TokenKind::LParen) {
            self.advance();
            if !self.check(&TokenKind::RParen) && !self.vocal_named_argument() {
                fields.push(field("strength", self.vocal_scalar(false)?));
                if !self.check(&TokenKind::RParen) {
                    self.expect(&TokenKind::Comma)?;
                }
            }
            let mut names = HashSet::new();
            while !self.check(&TokenKind::RParen) {
                let param = self.vocal_name()?;
                unique_field(&mut names, &param)?;
                self.expect(&TokenKind::Colon)?;
                params.push((param, self.vocal_scalar(false)?));
                if !self.check(&TokenKind::Comma) {
                    break;
                }
                self.advance();
            }
            self.expect(&TokenKind::RParen)?;
        }
        let span = self.span_from(start, self.previous().span);
        fields.push(field("params", object(params, span)));
        Ok(object(fields, span))
    }

    fn vocal_scalar(&mut self, base: bool) -> Result<Expression> {
        let token = self.peek().clone();
        if base && self.check_ident("base") {
            self.advance();
            return Ok(string(BASE, token.span));
        }
        match token.kind {
            TokenKind::Ident(name) => {
                self.advance();
                Ok(Spanned::new(Expr::Ident(name), token.span))
            }
            TokenKind::Plus | TokenKind::Minus
                if matches!(
                    self.peek_nth(1).map(|next| &next.kind),
                    Some(
                        TokenKind::Integer(_)
                            | TokenKind::Float(_)
                            | TokenKind::Frequency { .. }
                            | TokenKind::Duration { .. }
                            | TokenKind::Decibel(_)
                    )
                ) =>
            {
                self.advance();
                let value = self.parse_prefix()?;
                let span = self.span_from(token.span, value.span);
                match (token.kind, value.node) {
                    (TokenKind::Minus, Expr::Duration { value, unit }) => Ok(Spanned::new(
                        Expr::Duration {
                            value: -value,
                            unit,
                        },
                        span,
                    )),
                    (TokenKind::Minus, Expr::Frequency { value, unit }) => Ok(Spanned::new(
                        Expr::Frequency {
                            value: -value,
                            unit,
                        },
                        span,
                    )),
                    (TokenKind::Minus, node) => Ok(Spanned::new(
                        Expr::Unary {
                            op: UnaryOp::Neg,
                            operand: Box::new(Spanned::new(node, value.span)),
                        },
                        span,
                    )),
                    (_, node) => Ok(Spanned::new(node, span)),
                }
            }
            TokenKind::Integer(_)
            | TokenKind::Float(_)
            | TokenKind::Frequency { .. }
            | TokenKind::String(_)
            | TokenKind::Duration { .. }
            | TokenKind::Decibel(_) => self.parse_prefix(),
            TokenKind::LParen => self.vocal_computed(),
            _ => Err(self.vocal_expected(
                "expected a number, frequency, duration, string, or parenthesized expression",
            )),
        }
    }

    fn vocal_duration(&mut self, note: bool) -> Result<Expression> {
        match self.peek().kind {
            TokenKind::Duration { .. } => self.parse_prefix(),
            TokenKind::LParen => self.vocal_computed(),
            TokenKind::Integer(_) | TokenKind::Ratio { .. } if note => self.parse_prefix(),
            _ => Err(self.vocal_expected(if note {
                "a note needs a duration such as 1beat, 200ms, 4, or 1/4"
            } else {
                "this duration needs a unit such as ms, s, beats, or bars"
            })),
        }
    }

    fn vocal_computed(&mut self) -> Result<Expression> {
        let expression = self.parse_prefix()?;
        check_constant_expression(&expression)?;
        Ok(expression)
    }

    fn vocal_index(&mut self) -> Result<Expression> {
        if matches!(self.peek().kind, TokenKind::Integer(index) if index >= 0) {
            self.parse_prefix()
        } else {
            Err(self.vocal_expected("expected a nonnegative integer index"))
        }
    }

    fn vocal_entries(&mut self, mut entry: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        while !self.check(&TokenKind::RBrace) {
            if self.is_at_end() {
                return Err(ParseError::unexpected_eof(self.peek().span));
            }
            entry(self)?;
            if self.check(&TokenKind::Comma) {
                self.advance();
            } else if !self.check(&TokenKind::RBrace) && self.on_line(self.previous().span.end.line)
            {
                return Err(
                    self.vocal_expected("separate vocal score entries with a comma or newline")
                );
            }
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(())
    }

    fn vocal_assignment_follows(&self) -> bool {
        matches!(
            self.peek_nth(1).map(|token| &token.kind),
            Some(TokenKind::Colon | TokenKind::PlusEq)
        )
    }

    fn vocal_named_argument(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Ident(_))
            && matches!(
                self.peek_nth(1).map(|token| &token.kind),
                Some(TokenKind::Colon)
            )
    }

    fn vocal_name(&mut self) -> Result<Spanned<String>> {
        let token = self.expect_ident()?;
        let TokenKind::Ident(name) = token.kind else {
            unreachable!()
        };
        Ok(Spanned::new(name, token.span))
    }

    fn on_line(&self, line: u32) -> bool {
        self.peek().span.start.line == line
    }

    fn finished_row_header(&self, start: Span) -> Result<()> {
        if self.previous().span.end.line == start.start.line {
            Ok(())
        } else {
            Err(ParseError::custom(
                "a vocal row header must fit on one line",
                self.previous().span,
            ))
        }
    }

    fn vocal_expected(&self, message: &str) -> ParseError {
        ParseError::custom(message, self.peek().span)
    }
}

fn is_boundary(name: &str) -> bool {
    matches!(
        name,
        "start" | "beat" | "vowel" | "offglide" | "coda" | "end"
    )
}

fn check_constant_expression(expression: &Expression) -> Result<()> {
    match &expression.node {
        Expr::Integer(_)
        | Expr::Float(_)
        | Expr::String(_)
        | Expr::Ident(_)
        | Expr::Pitch { .. }
        | Expr::Frequency { .. }
        | Expr::Duration { .. }
        | Expr::Decibel(_)
        | Expr::Ratio { .. } => Ok(()),
        Expr::Paren(inner)
        | Expr::Unary {
            op: UnaryOp::Neg,
            operand: inner,
        } => check_constant_expression(inner),
        Expr::Binary {
            op:
                BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Mod
                | BinaryOp::Pow,
            left,
            right,
        } => {
            check_constant_expression(left)?;
            check_constant_expression(right)
        }
        _ => Err(ParseError::custom(
            "use literals, constants, parameters, or arithmetic in a computed vocal value",
            expression.span,
        )),
    }
}

fn unique_field(names: &mut HashSet<String>, name: &Spanned<String>) -> Result<()> {
    if names.insert(name.node.clone()) {
        Ok(())
    } else {
        Err(ParseError::custom(
            format!("{} is already assigned in this block", name.node),
            name.span,
        ))
    }
}

fn movement(
    span: Span,
    scope: Option<(usize, bool)>,
    start: Expression,
    end: Expression,
    body: Field,
) -> Expression {
    let mut fields = vec![
        field("start", start),
        field("end", end),
        field("source", location(span)),
        body,
    ];
    if let Some((row, local)) = scope {
        fields.push(field("row", integer(row, span)));
        fields.push(field("local", boolean(local, span)));
    }
    object(fields, span)
}

fn point(anchor: &str, span: Span) -> Expression {
    object(
        vec![
            field("anchor", string(anchor, span)),
            field("source", location(span)),
        ],
        span,
    )
}

fn location(span: Span) -> Expression {
    string(
        format!(
            "{}:{}–{}:{}",
            span.start.line, span.start.column, span.end.line, span.end.column
        ),
        span,
    )
}

fn field(key: &str, value: Expression) -> Field {
    (Spanned::new(key.to_owned(), value.span), value)
}

fn object(fields: Vec<Field>, span: Span) -> Expression {
    Spanned::new(Expr::Object(fields), span)
}

fn array(values: Vec<Expression>, span: Span) -> Expression {
    Spanned::new(Expr::Array(values), span)
}

fn as_string(value: Spanned<String>) -> Expression {
    Spanned::new(Expr::String(value.node), value.span)
}

fn string(value: impl Into<String>, span: Span) -> Expression {
    Spanned::new(Expr::String(value.into()), span)
}

fn integer(value: usize, span: Span) -> Expression {
    Spanned::new(Expr::Integer(value as i64), span)
}

fn boolean(value: bool, span: Span) -> Expression {
    Spanned::new(Expr::Bool(value), span)
}
