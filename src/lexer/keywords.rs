use super::token::TokenKind;

/// Look up a keyword by name, returning the corresponding TokenKind if found.
pub fn lookup_keyword(name: &str) -> Option<TokenKind> {
    match name {
        "fn" => Some(TokenKind::Fn),
        "let" => Some(TokenKind::Let),
        "var" => Some(TokenKind::Var),
        "const" => Some(TokenKind::Const),
        "ctx" => Some(TokenKind::Ctx),
        "type" => Some(TokenKind::Type),
        "match" => Some(TokenKind::Match),
        "if" => Some(TokenKind::If),
        "else" => Some(TokenKind::Else),
        "for" => Some(TokenKind::For),
        "while" => Some(TokenKind::While),
        "in" => Some(TokenKind::In),
        "return" => Some(TokenKind::Return),
        "break" => Some(TokenKind::Break),
        "continue" => Some(TokenKind::Continue),
        "import" => Some(TokenKind::Import),
        "export" => Some(TokenKind::Export),
        "from" => Some(TokenKind::From),
        "as" => Some(TokenKind::As),
        "synth" => Some(TokenKind::Synth),
        "instrument" => Some(TokenKind::Instrument),
        "effect" => Some(TokenKind::Effect),
        "track" => Some(TokenKind::Track),
        "pattern" => Some(TokenKind::Pattern),
        "drums" => Some(TokenKind::Drums),
        "section" => Some(TokenKind::Section),
        "song" => Some(TokenKind::Song),
        "piece" => Some(TokenKind::Piece),
        "layer" => Some(TokenKind::Layer),
        "bus" => Some(TokenKind::Bus),
        "master" => Some(TokenKind::Master),
        "node" => Some(TokenKind::Node),
        "mod" => Some(TokenKind::Mod),
        "audio" => Some(TokenKind::Audio),
        "sample" => Some(TokenKind::Sample),
        "duck" => Some(TokenKind::Duck),
        "true" => Some(TokenKind::True),
        "false" => Some(TokenKind::False),
        "none" => Some(TokenKind::None),
        // Keyword aliases for boolean operators — equivalent to &&, ||, !
        "and" => Some(TokenKind::AmpAmp),
        "or"  => Some(TokenKind::PipePipe),
        "not" => Some(TokenKind::Bang),
        "with" => Some(TokenKind::With),
        "at" => Some(TokenKind::At),
        "plays" => Some(TokenKind::Plays),
        "over" => Some(TokenKind::Over),
        "out" => Some(TokenKind::Out),
        _ => None,
    }
}

/// A name to use in place of `keyword`, for the error that says it is taken.
pub fn other_name(keyword: &str) -> String {
    match keyword {
        "drums" => "kit",
        "synth" | "instrument" => "lead",
        "track" => "melody",
        "pattern" => "riff",
        "section" => "verse",
        "song" | "piece" => "tune",
        "layer" => "texture",
        "bus" => "group_fx",
        "master" => "main_mix",
        "audio" => "sound",
        "sample" => "clip",
        "effect" => "fx",
        "over" => "overlay",
        "out" => "output",
        _ => return format!("my_{keyword}"),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keywords() {
        assert_eq!(lookup_keyword("fn"), Some(TokenKind::Fn));
        assert_eq!(lookup_keyword("let"), Some(TokenKind::Let));
        assert_eq!(lookup_keyword("synth"), Some(TokenKind::Synth));
        assert_eq!(lookup_keyword("pattern"), Some(TokenKind::Pattern));
        assert_eq!(lookup_keyword("true"), Some(TokenKind::True));
        assert_eq!(lookup_keyword("false"), Some(TokenKind::False));
    }

    #[test]
    fn test_non_keywords() {
        assert_eq!(lookup_keyword("foo"), None);
        assert_eq!(lookup_keyword("Function"), None);
        assert_eq!(lookup_keyword("LET"), None);
    }

    #[test]
    fn the_other_name_of_a_keyword_is_not_a_keyword() {
        for keyword in ["drums", "synth", "instrument", "track", "pattern", "section", "song", "layer", "bus", "master", "audio", "sample", "effect", "over", "out", "at"] {
            assert!(lookup_keyword(keyword).is_some(), "`{keyword}` is a keyword");
            assert_eq!(lookup_keyword(&other_name(keyword)), None, "the other name of `{keyword}` must be free");
        }
    }
}
