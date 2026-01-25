use super::token::Location;

/// Saved cursor state for backtracking.
#[derive(Debug, Clone)]
pub struct CursorState {
    pos: usize,
    location: Location,
}

/// Low-level character iterator with peek and backtrack support.
pub struct Cursor<'a> {
    source: &'a str,
    chars: std::str::Chars<'a>,
    pos: usize,
    location: Location,
}

impl<'a> Cursor<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            chars: source.chars(),
            pos: 0,
            location: Location::default(),
        }
    }

    /// Returns the current position in bytes.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Returns the current location (line, column).
    pub fn location(&self) -> Location {
        self.location
    }

    /// Peek at the next character without consuming it.
    pub fn peek(&self) -> Option<char> {
        self.chars.clone().next()
    }

    /// Peek at the nth character ahead (0 = next character).
    pub fn peek_nth(&self, n: usize) -> Option<char> {
        self.chars.clone().nth(n)
    }

    /// Returns true if there are no more characters.
    #[allow(dead_code)]
    pub fn is_eof(&self) -> bool {
        self.peek().is_none()
    }

    /// Advance and return the next character.
    pub fn advance(&mut self) -> Option<char> {
        let c = self.chars.next()?;
        self.pos += c.len_utf8();
        if c == '\n' {
            self.location.line += 1;
            self.location.column = 1;
        } else {
            self.location.column += 1;
        }
        self.location.offset = self.pos;
        Some(c)
    }

    /// Advance if the next character matches the predicate.
    pub fn advance_if(&mut self, pred: impl FnOnce(char) -> bool) -> Option<char> {
        if self.peek().is_some_and(pred) {
            self.advance()
        } else {
            None
        }
    }

    /// Advance while the predicate returns true, returning the consumed string.
    pub fn advance_while(&mut self, mut pred: impl FnMut(char) -> bool) -> &'a str {
        let start = self.pos;
        while self.peek().is_some_and(&mut pred) {
            self.advance();
        }
        &self.source[start..self.pos]
    }

    /// Save the current state for potential backtracking.
    pub fn save_state(&self) -> CursorState {
        CursorState {
            pos: self.pos,
            location: self.location,
        }
    }

    /// Restore a previously saved state.
    pub fn restore_state(&mut self, state: CursorState) {
        self.pos = state.pos;
        self.location = state.location;
        self.chars = self.source[self.pos..].chars();
    }

    /// Get a slice of the source from start to current position.
    pub fn slice_from(&self, start: usize) -> &'a str {
        &self.source[start..self.pos]
    }

    /// Get the remaining source text.
    pub fn remaining(&self) -> &'a str {
        &self.source[self.pos..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_basic_iteration() {
        let mut cursor = Cursor::new("abc");
        assert_eq!(cursor.advance(), Some('a'));
        assert_eq!(cursor.advance(), Some('b'));
        assert_eq!(cursor.advance(), Some('c'));
        assert_eq!(cursor.advance(), None);
    }

    #[test]
    fn test_peek() {
        let mut cursor = Cursor::new("abc");
        assert_eq!(cursor.peek(), Some('a'));
        assert_eq!(cursor.peek_nth(0), Some('a'));
        assert_eq!(cursor.peek_nth(1), Some('b'));
        assert_eq!(cursor.peek_nth(2), Some('c'));
        assert_eq!(cursor.peek_nth(3), None);
        cursor.advance();
        assert_eq!(cursor.peek(), Some('b'));
    }

    #[test]
    fn test_location_tracking() {
        let mut cursor = Cursor::new("ab\ncd");
        cursor.advance(); // a
        assert_eq!(cursor.location().line, 1);
        assert_eq!(cursor.location().column, 2);
        cursor.advance(); // b
        cursor.advance(); // \n
        assert_eq!(cursor.location().line, 2);
        assert_eq!(cursor.location().column, 1);
        cursor.advance(); // c
        assert_eq!(cursor.location().line, 2);
        assert_eq!(cursor.location().column, 2);
    }

    #[test]
    fn test_backtracking() {
        let mut cursor = Cursor::new("abc");
        cursor.advance();
        let state = cursor.save_state();
        cursor.advance();
        cursor.advance();
        assert!(cursor.is_eof());
        cursor.restore_state(state);
        assert_eq!(cursor.peek(), Some('b'));
    }

    #[test]
    fn test_advance_while() {
        let mut cursor = Cursor::new("abc123");
        let letters = cursor.advance_while(|c| c.is_alphabetic());
        assert_eq!(letters, "abc");
        assert_eq!(cursor.peek(), Some('1'));
    }
}
