use super::TokenKind;

/// Recognize IPA only in a phrase row header, before the host lexer can
/// interpret characters inside it as strings, comments, or operators.
#[derive(Default)]
pub(super) struct PhraseScan {
    head: Head,
    row: Row,
    nested: usize,
    line: u32,
}

#[derive(Default)]
enum Head {
    #[default]
    Outside,
    Keyword,
    Name,
    Body,
}

#[derive(Default)]
enum Row {
    #[default]
    Other,
    Start,
    At,
    Label,
    Caption,
}

impl PhraseScan {
    pub(super) fn at_ipa(&self, line: u32) -> bool {
        matches!(self.head, Head::Body)
            && self.nested == 0
            && (line > self.line || matches!(self.row, Row::Start | Row::Label | Row::Caption))
    }

    pub(super) fn see(&mut self, kind: &TokenKind, line: u32, end_line: u32) {
        use TokenKind::*;

        if matches!(kind, LineComment(_) | BlockComment(_) | DocComment(_)) {
            return;
        }
        if matches!(self.head, Head::Body) {
            if self.nested == 0 {
                if line > self.line {
                    self.row = Row::Start;
                }
                self.row = match (&self.row, kind) {
                    (_, RBrace) => {
                        self.head = Head::Outside;
                        Row::Other
                    }
                    (_, Comma) => Row::Start,
                    (Row::Start, AtSign) => Row::At,
                    (Row::At, Ident(_)) => Row::Label,
                    (Row::Start | Row::Label, String(_)) => Row::Caption,
                    _ => Row::Other,
                };
            }
            match kind {
                LBrace | LParen | LBracket => self.nested += 1,
                RBrace | RParen | RBracket => self.nested = self.nested.saturating_sub(1),
                _ => {}
            }
        } else {
            self.head = match (&self.head, kind) {
                (Head::Name, LBrace) => {
                    self.row = Row::Start;
                    Head::Body
                }
                (Head::Keyword, Ident(_)) => Head::Name,
                (_, Ident(word)) if word == "phrase" => Head::Keyword,
                _ => Head::Outside,
            };
        }
        self.line = end_line;
    }
}
