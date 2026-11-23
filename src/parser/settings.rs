//! Blocks of `key: value` settings, and the declarations that carry them:
//! a track's settings, `group`, `marker` and the `section "…" at … to …` range.

use super::ast::*;
use super::error::ParseError;
use super::Parser;
use crate::lexer::TokenKind;

/// The kind of value a setting takes.
#[derive(Clone, Copy)]
enum Kind {
    /// `true` or `false`.
    Bool,
    /// A string in quotes.
    Text,
    /// The identifier of a group.
    Group,
    /// A level: `0.8` or `-3db`.
    Level,
}

const TRACK_SETTINGS: &[(&str, Kind)] = &[
    ("mute", Kind::Bool),
    ("solo", Kind::Bool),
    ("solo_safe", Kind::Bool),
    ("bypass", Kind::Bool),
    ("group", Kind::Group),
    ("color", Kind::Text),
    ("icon", Kind::Text),
    ("note", Kind::Text),
];

const GROUP_SETTINGS: &[(&str, Kind)] = &[
    ("volume", Kind::Level),
    ("mute", Kind::Bool),
    ("solo", Kind::Bool),
    ("collapsed", Kind::Bool),
    ("color", Kind::Text),
];

const MARKER_SETTINGS: &[(&str, Kind)] = &[("color", Kind::Text)];

impl<'a> Parser<'a> {
    /// Whether the next tokens start a `key: value` line.
    fn at_setting(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Ident(_))
            && self.peek_nth(1).is_some_and(|t| matches!(t.kind, TokenKind::Colon))
    }

    /// Reads `key: value` lines until the next token does not start one. A
    /// `,` or `;` may end a line.
    pub(super) fn parse_settings(&mut self) -> Result<Vec<Setting>, ParseError> {
        let mut settings = Vec::new();
        while self.at_setting() {
            let key_token = self.advance();
            let key = Spanned::new(self.token_to_string(&key_token), key_token.span);
            self.expect(&TokenKind::Colon)?;
            let value = self.parse_expr()?;
            settings.push(Setting { key, value });
            if self.check(&TokenKind::Semi) || self.check(&TokenKind::Comma) {
                self.advance();
            }
        }
        Ok(settings)
    }

    /// Checks the settings of a track and records an error for each one that
    /// is wrong. The errors do not stop the parse.
    pub(super) fn check_track_settings(&mut self, track: &str, settings: &[Setting]) {
        self.check_settings(&format!("track `{track}`"), "A track", TRACK_SETTINGS, settings);
    }

    fn check_settings(&mut self, owner: &str, kind: &str, allowed: &[(&str, Kind)], settings: &[Setting]) {
        let mut seen: Vec<&str> = Vec::new();
        for setting in settings {
            let key = setting.key.node.as_str();
            let Some((_, value_kind)) = allowed.iter().find(|(name, _)| *name == key) else {
                let names: Vec<&str> = allowed.iter().map(|(name, _)| *name).collect();
                self.errors.push(ParseError::custom(
                    format!("In {owner}, `{key}` is not a setting. {kind} can set {}.", list(&names)),
                    setting.key.span,
                ));
                continue;
            };
            if seen.contains(&key) {
                self.errors.push(ParseError::custom(
                    format!("In {owner}, `{key}` is set twice. Keep one of the two lines."),
                    setting.key.span,
                ));
            }
            seen.push(key);
            if let Some(problem) = wrong_value(key, *value_kind, &setting.value.node) {
                self.errors.push(ParseError::custom(format!("In {owner}, {problem}"), setting.value.span));
            }
        }
    }

    /// Whether `group` starts a group declaration: a word follows it, then a
    /// name string or `{`.
    pub(super) fn at_group_decl(&self) -> bool {
        let word = self.peek_nth(1).is_some_and(|t| {
            matches!(t.kind, TokenKind::Ident(_)) || self.token_to_string(t).chars().all(|c| c.is_ascii_lowercase())
        });
        let then = self.peek_nth(2).is_some_and(|t| matches!(t.kind, TokenKind::String(_) | TokenKind::LBrace));
        word && then
    }

    /// `group beats "Drums" { volume: 0.8  mute: true }`. The current token
    /// is the identifier `group`.
    pub(super) fn parse_group_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start = self.advance().span;
        if !matches!(self.peek().kind, TokenKind::Ident(_)) {
            let word = self.token_to_string(self.peek());
            return Err(ParseError::custom(
                format!("The language uses the word `{word}`, so a group cannot take it as its identifier. Try `{word}_group`."),
                self.peek().span,
            ));
        }
        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();
        self.expect(&TokenKind::LBrace)?;
        let settings = self.parse_settings()?;
        let end = self.expect(&TokenKind::RBrace)?.span;
        self.check_settings(&format!("group `{}`", name.node), "A group", GROUP_SETTINGS, &settings);
        Ok(Spanned::new(Item::Group(GroupDecl { name, label, settings }), self.span_from(start, end)))
    }

    /// `marker "Drop" at bar(8)`, with an optional `{ color: "…" }`. The
    /// current token is the identifier `marker`.
    pub(super) fn parse_marker_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start = self.advance().span;
        let name_token = self.expect_string()?;
        let name = Spanned::new(self.string_token_content(&name_token), name_token.span);
        self.expect(&TokenKind::At)?;
        let at = self.parse_expr()?;
        let mut end = at.span;
        let mut settings = Vec::new();
        if self.check(&TokenKind::LBrace) {
            self.advance();
            settings = self.parse_settings()?;
            end = self.expect(&TokenKind::RBrace)?.span;
        }
        let owner = format!("marker \"{}\"", name.node);
        self.check_settings(&owner, "A marker", MARKER_SETTINGS, &settings);
        self.check_timeline_place(&owner, &at);
        Ok(Spanned::new(Item::Marker(MarkerDecl { name, at, settings }), self.span_from(start, end)))
    }

    /// `section "Intro" at bar(0) to bar(8)`. The current token is `section`
    /// and the next one is a string.
    pub(super) fn parse_section_range_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_span = self.advance().span;
        let name_token = self.expect_string()?;
        let name = Spanned::new(self.string_token_content(&name_token), name_token.span);
        self.expect(&TokenKind::At)?;
        let start = self.parse_expr()?;
        self.expect_ident_str("to")?;
        let end = self.parse_expr()?;
        let owner = format!("section \"{}\"", name.node);
        self.check_timeline_place(&owner, &start);
        self.check_timeline_place(&owner, &end);
        if let (Some(from), Some(to)) = (bar_number(&start.node), bar_number(&end.node)) {
            if to <= from {
                self.errors.push(ParseError::custom(
                    format!("In {owner}, the end `bar({})` must come after the start `bar({})`.", number(to), number(from)),
                    end.span,
                ));
            }
        }
        let span = self.span_from(start_span, end.span);
        Ok(Spanned::new(Item::SectionRange(SectionRangeDecl { name, start, end }), span))
    }

    /// A place on the timeline is `bar(n)` with `n` at 0 or more.
    fn check_timeline_place(&mut self, owner: &str, place: &Spanned<Expr>) {
        match bar_number(&place.node) {
            Some(n) if n < 0.0 => self.errors.push(ParseError::custom(
                format!("In {owner}, `bar({})` is before the start of the song. The song starts at `bar(0)`.", number(n)),
                place.span,
            )),
            Some(_) => {}
            None => self.errors.push(ParseError::custom(
                format!("In {owner}, a place on the timeline is written `bar(n)`, such as `bar(8)`."),
                place.span,
            )),
        }
    }

    /// Records an error for each track whose `group:` names no group.
    pub(super) fn check_group_references(&mut self, items: &[Spanned<Item>]) {
        let groups: Vec<&str> = items
            .iter()
            .filter_map(|item| match &item.node {
                Item::Group(group) => Some(group.name.node.as_str()),
                _ => None,
            })
            .collect();
        for item in items {
            let Item::Track(track) = &item.node else { continue };
            for setting in track.settings.iter().filter(|s| s.key.node == "group") {
                let Expr::Ident(group) = &setting.value.node else { continue };
                if groups.contains(&group.as_str()) {
                    continue;
                }
                let known = if groups.is_empty() {
                    "The song declares no group.".to_string()
                } else {
                    format!("The groups are {}.", list(&groups))
                };
                self.errors.push(ParseError::custom(
                    format!(
                        "In track `{}`, there is no group `{group}`. {known} Declare it with `group {group} {{ }}`.",
                        track.name.node
                    ),
                    setting.value.span,
                ));
            }
        }
    }
}

/// What is wrong with `value` for the setting `key`, as the end of a
/// sentence. `None` when it is right.
fn wrong_value(key: &str, kind: Kind, value: &Expr) -> Option<String> {
    let ok = match kind {
        Kind::Bool => matches!(value, Expr::Bool(_)),
        Kind::Text => matches!(value, Expr::String(_)),
        Kind::Group => matches!(value, Expr::Ident(_)),
        Kind::Level => level(value).is_some_and(|l| l >= 0.0),
    };
    if ok {
        return None;
    }
    let found = describe(value);
    Some(match kind {
        Kind::Bool => format!("`{key}` is `true` or `false`, not {found}."),
        Kind::Text => format!("`{key}` is text in quotes, such as `{key}: \"…\"`, not {found}."),
        Kind::Group => format!("`{key}` is the identifier of a group, such as `group: drums`, not {found}."),
        Kind::Level => format!("`{key}` is a level such as `0.8` or `-3db`, not {found}."),
    })
}

/// A level as a linear gain: `0.8`, `1`, or decibels.
pub fn level(value: &Expr) -> Option<f64> {
    match value {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Float(x) => Some(*x),
        Expr::Decibel(db) => Some(10f64.powf(db / 20.0)),
        Expr::Unary { op: UnaryOp::Neg, operand } => match &operand.node {
            Expr::Decibel(db) => Some(10f64.powf(-db / 20.0)),
            Expr::Integer(_) | Expr::Float(_) => Some(-1.0),
            _ => None,
        },
        _ => None,
    }
}

/// `n` in `bar(n)`.
pub fn bar_number(value: &Expr) -> Option<f64> {
    let Expr::Call { callee, args } = value else { return None };
    let Expr::Ident(name) = &callee.node else { return None };
    if name != "bar" || args.len() != 1 || args[0].name.is_some() {
        return None;
    }
    match &args[0].value.node {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Float(x) => Some(*x),
        Expr::Unary { op: UnaryOp::Neg, operand } => match &operand.node {
            Expr::Integer(n) => Some(-(*n as f64)),
            Expr::Float(x) => Some(-x),
            _ => None,
        },
        _ => None,
    }
}

fn describe(value: &Expr) -> String {
    match value {
        Expr::Ident(name) => format!("`{name}`"),
        Expr::String(text) => format!("\"{text}\""),
        Expr::Integer(n) => format!("`{n}`"),
        Expr::Float(x) => format!("`{x}`"),
        Expr::Bool(b) => format!("`{b}`"),
        _ => "this value".to_string(),
    }
}

fn number(x: f64) -> String {
    if x.fract() == 0.0 { format!("{}", x as i64) } else { format!("{x}") }
}

/// `a, b and c`.
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
