//! Parser for the Lovelace music DSL.
//!
//! This module implements a hand-written recursive descent parser with Pratt
//! expression parsing. It consumes tokens from the lexer and produces a typed AST.

pub mod ast;
pub mod error;
mod expr;
pub(crate) mod phrase;
mod settings;

pub use settings::{bar_number, clip_length, clip_place, level, semitones};

use crate::lexer::{Span, Token, TokenKind};
use ast::*;
use error::{ParseError, ParseResult};

/// Wire a config-block `mod = …` binding into the chain's modulated effect.
///
/// `synth S = saw(49hz) -> lpf_mod(340hz, mod_depth: 900) { mod = lfo(4hz) }`
/// desugars to a graph whose `out` is the chain — but nothing in that chain
/// referred to the binding, so the modulator was compiled to a local, never
/// read, and dropped. The song rendered a *static* filter, silently: byte-for-byte
/// identical to omitting the block. Five example songs shipped a dead wobble.
///
/// The block's whole purpose is to name the modulation source for the `*_mod`
/// call it is attached to, so that is what it now does — the binding is spliced
/// in as the modulator argument (slot 1, per `lpf_mod(base, mod_signal, depth,
/// res)`). Filling that slot also un-shifts the later arguments, which is why
/// `res:` had no effect before.
///
/// Only a binding named exactly `mod` is spliced; `amp_env` and other named
/// config entries stay ordinary bindings. Only the *last* `*_mod` call in the
/// chain is targeted — the one the block visually attaches to.
fn splice_mod_binding(out: &mut Spanned<Expr>, config: &[NodeDecl]) {
    let Some(binding) = config.iter().find(|n| n.name.node == "mod") else {
        return;
    };
    let span = binding.name.span;
    if let Some(args) = last_mod_call_args(out) {
        // Already has a modulator in the slot (positional form) — leave it be.
        if args.iter().filter(|a| a.name.is_none()).count() >= 2 {
            return;
        }
        let reference = CallArg {
            name: None,
            value: Spanned::new(Expr::Ident("mod".to_string()), span),
        };
        let insert_at = args.iter().position(|a| a.name.is_some()).unwrap_or(args.len());
        args.insert(insert_at, reference);
    }
}

/// The argument list of the last `*_mod(…)` call in a signal chain, if any.
fn last_mod_call_args(expr: &mut Spanned<Expr>) -> Option<&mut Vec<CallArg>> {
    match &mut expr.node {
        // A chain `a -> b` attaches the block to its right-hand end.
        Expr::Binary { op: BinaryOp::Arrow, left, right } => {
            if let found @ Some(_) = last_mod_call_args(right) {
                return found;
            }
            last_mod_call_args(left)
        }
        Expr::Paren(inner) => last_mod_call_args(inner),
        Expr::Call { callee, args } => match &callee.node {
            Expr::Ident(name) if name.ends_with("_mod") => Some(args),
            _ => None,
        },
        _ => None,
    }
}

/// The Lovelace parser.
pub struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    errors: Vec<ParseError>,
    _source: std::marker::PhantomData<&'a str>,
}

impl<'a> Parser<'a> {
    /// Create a new parser from a token stream. Comments are trivia: they may
    /// sit between any two tokens, so they never reach the grammar.
    pub fn new(tokens: Vec<Token>) -> Self {
        let tokens = tokens
            .into_iter()
            .filter(|token| {
                !matches!(
                    token.kind,
                    TokenKind::LineComment(_) | TokenKind::BlockComment(_) | TokenKind::DocComment(_)
                )
            })
            .collect();
        Self {
            tokens,
            pos: 0,
            errors: Vec::new(),
            _source: std::marker::PhantomData,
        }
    }

    /// Parse the source into an AST.
    pub fn parse(source: &str) -> ParseResult<Program> {
        let mut lexer = crate::lexer::Lexer::new(source);
        let tokens = lexer.tokenize();
        let mut parser = Self::new(tokens);
        parser.parse_program()
    }

    /// Parse a complete program.
    pub fn parse_program(&mut self) -> ParseResult<Program> {
        let mut items = Vec::new();

        while !self.is_at_end() {
            match self.parse_item() {
                Ok(item) => items.push(item),
                Err(e) => {
                    self.errors.push(e);
                    self.synchronize();
                }
            }
        }

        self.check_group_references(&items);
        self.check_clip_patterns(&items);
        self.check_changes(&items);

        if self.errors.is_empty() {
            ParseResult::ok(Program::new(items))
        } else {
            ParseResult::with_errors(Program::new(items), std::mem::take(&mut self.errors))
        }
    }

    /// Parse a single item (declaration or expression).
    pub fn parse_item(&mut self) -> Result<Spanned<Item>, ParseError> {
        let token = self.peek().clone();
        let start_span = token.span;

        match &token.kind {
            TokenKind::Const => self.parse_const(),
            TokenKind::Let => self.parse_let_decl(),
            TokenKind::Var => self.parse_var_decl(),
            TokenKind::Ctx => self.parse_ctx_decl(),
            TokenKind::Fn => {
                // If the token after `fn` is `(`, it's a lambda expression used as a
                // statement (e.g. assigned via `let f = fn(x) { x }`), not a named
                // function declaration.  Route through the expression parser so that
                // `parse_primary` → `parse_lambda` handles it correctly.
                if self.peek_nth(1).map(|t| &t.kind) == Some(&TokenKind::LParen) {
                    let expr = self.parse_expr()?;
                    Ok(Spanned::new(Item::Expr(expr.clone()), expr.span))
                } else {
                    self.parse_fn_decl()
                }
            }
            TokenKind::Type => self.parse_type_decl(),
            TokenKind::Synth => self.parse_synth_decl(),
            TokenKind::Instrument => self.parse_instrument_decl(),
            TokenKind::Effect => self.parse_effect_decl(),
            TokenKind::Pattern => self.parse_pattern_decl(),
            TokenKind::Drums => self.parse_drums_decl(),
            TokenKind::Track => self.parse_track_decl(),
            TokenKind::Section if matches!(self.peek_nth(1).map(|t| &t.kind), Some(TokenKind::String(_))) => {
                self.parse_section_range_decl()
            }
            TokenKind::Section => self.parse_section_decl(),
            TokenKind::Ident(word) if self.at_vocal_declaration(word) => {
                self.parse_vocal_declaration(word == "gesture")
            }
            TokenKind::Ident(word) if word == "group" && self.at_group_decl() => {
                self.parse_group_decl()
            }
            TokenKind::Ident(word) if word == "marker" && matches!(self.peek_nth(1).map(|t| &t.kind), Some(TokenKind::String(_))) => {
                self.parse_marker_decl()
            }
            TokenKind::Ident(word) if (word == "tempo" || word == "time") && self.at_change_decl() => {
                self.parse_change_decl()
            }
            TokenKind::Song => self.parse_song_decl(),
            TokenKind::Piece => self.parse_piece_decl(),
            TokenKind::Audio => self.parse_audio_decl(),
            TokenKind::Sample => self.parse_sample_decl(),
            TokenKind::Duck => self.parse_duck_decl(),
            TokenKind::Bus => self.parse_bus_decl(),
            TokenKind::Master => self.parse_master_decl(),
            TokenKind::Import => self.parse_import_decl(),
            TokenKind::From => self.parse_from_import_decl(),
            TokenKind::Export => self.parse_export_decl(),
            TokenKind::Eof => Err(ParseError::unexpected_eof(start_span)),
            _ => {
                let expr = self.parse_expr()?;
                // Check for compound assignment: `lvalue op= expr` (desugar to `lvalue = lvalue op expr`)
                let compound_op = match self.peek().kind {
                    TokenKind::PlusEq  => Some(BinaryOp::Add),
                    TokenKind::MinusEq => Some(BinaryOp::Sub),
                    TokenKind::StarEq  => Some(BinaryOp::Mul),
                    TokenKind::SlashEq => Some(BinaryOp::Div),
                    _ => None,
                };
                // Check for plain or compound assignment
                if compound_op.is_some() || self.check(&TokenKind::Eq) {
                    if compound_op.is_some() {
                        self.advance(); // consume `+=` / `-=` / `*=` / `/=`
                    } else {
                        self.advance(); // consume `=`
                    }
                    let rhs = self.parse_expr()?;
                    // For compound ops, desugar `x op= rhs` → value = `x op rhs`
                    let value = if let Some(op) = compound_op {
                        let binop_span = self.span_from(expr.span, rhs.span);
                        Spanned::new(
                            Expr::Binary {
                                op,
                                left: Box::new(expr.clone()),
                                right: Box::new(rhs),
                            },
                            binop_span,
                        )
                    } else {
                        rhs
                    };
                    let span = self.span_from(expr.span, value.span);
                    let target = match expr.node {
                        Expr::Ident(ref name) => {
                            AssignTarget::Var(Spanned::new(name.clone(), expr.span))
                        }
                        Expr::Index { ref object, ref index } => {
                            match &object.node {
                                Expr::Ident(name) => AssignTarget::Index {
                                    object: Spanned::new(name.clone(), object.span),
                                    index: *index.clone(),
                                },
                                _ => return Err(ParseError::custom(
                                    "complex index lvalue not supported",
                                    expr.span,
                                )),
                            }
                        }
                        Expr::Member { ref object, ref field } => {
                            match &object.node {
                                Expr::Ident(name) => AssignTarget::Prop {
                                    object: Spanned::new(name.clone(), object.span),
                                    field: field.clone(),
                                },
                                _ => return Err(ParseError::custom(
                                    "complex member lvalue not supported",
                                    expr.span,
                                )),
                            }
                        }
                        _ => return Err(ParseError::custom(
                            "invalid assignment target",
                            expr.span,
                        )),
                    };
                    Ok(Spanned::new(
                        Item::Assign(AssignStmt { target, value }),
                        span,
                    ))
                } else {
                    Ok(Spanned::new(Item::Expr(expr.clone()), expr.span))
                }
            }
        }
    }

    // =========================================================================
    // Declaration parsers
    // =========================================================================

    /// Parse a const declaration: `const NAME = expr`
    fn parse_const(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Const)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        self.expect(&TokenKind::Eq)?;
        let value = self.parse_expr()?;

        Ok(Spanned::new(
            Item::Const(ConstDecl { name, value }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a let declaration: `let name [: Type] = expr`
    fn parse_let_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Let)?;
        let start_span = start_token.span;

        // Accept `_` as a wildcard binding that discards the value.
        let name_token = if self.check(&TokenKind::Underscore) {
            self.advance()
        } else {
            self.expect_ident()?
        };
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        let ty = if self.check(&TokenKind::Colon) {
            self.advance();
            Some(self.parse_type()?)
        } else {
            None
        };

        self.expect(&TokenKind::Eq)?;
        let value = self.parse_expr()?;

        Ok(Spanned::new(
            Item::Let(LetDecl { name, ty, value }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a var declaration: `var name [: Type] = expr`
    fn parse_var_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Var)?;
        let start_span = start_token.span;

        // Accept `_` as a wildcard binding that discards the value.
        let name_token = if self.check(&TokenKind::Underscore) {
            self.advance()
        } else {
            self.expect_ident()?
        };
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        let ty = if self.check(&TokenKind::Colon) {
            self.advance();
            Some(self.parse_type()?)
        } else {
            None
        };

        self.expect(&TokenKind::Eq)?;
        let value = self.parse_expr()?;

        Ok(Spanned::new(
            Item::Var(VarDecl { name, ty, value }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a ctx declaration: `ctx name = expr [-> expr over expr [easing]]`
    fn parse_ctx_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Ctx)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        self.expect(&TokenKind::Eq)?;
        // Parse with Sequence precedence to stop at Arrow (->)
        let value = self.parse_expr_with_precedence(expr::Precedence::Sequence)?;

        // Check for transition: `-> target over duration [easing]`
        let transition = if self.check(&TokenKind::Arrow) {
            self.advance();
            let target = self.parse_expr()?;
            self.expect(&TokenKind::Over)?;
            let duration = self.parse_expr()?;

            // Optional easing
            let easing = if !self.check_item_start() && !self.is_at_end() {
                if let TokenKind::Ident(_) = &self.peek().kind {
                    Some(self.parse_expr()?)
                } else {
                    None
                }
            } else {
                None
            };

            Some(CtxTransition {
                target,
                duration,
                easing,
            })
        } else {
            None
        };

        Ok(Spanned::new(
            Item::Ctx(CtxDecl {
                name,
                value,
                transition,
            }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a fn declaration: `fn name[<T>](params) [-> Type] { body }`
    fn parse_fn_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Fn)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        // Type parameters
        let type_params = if self.check(&TokenKind::Lt) {
            self.advance();
            let mut params = Vec::new();
            while !self.check(&TokenKind::Gt) && !self.is_at_end() {
                let param_token = self.expect_ident()?;
                params.push(Spanned::new(
                    self.token_to_string(&param_token),
                    param_token.span,
                ));
                if !self.check(&TokenKind::Gt) {
                    self.expect(&TokenKind::Comma)?;
                }
            }
            self.expect(&TokenKind::Gt)?;
            params
        } else {
            Vec::new()
        };

        let params = self.parse_params()?;

        let return_ty = if self.check(&TokenKind::Arrow) {
            self.advance();
            Some(self.parse_type()?)
        } else {
            None
        };

        self.expect(&TokenKind::LBrace)?;
        let body = self.parse_block_contents()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Fn(FnDecl {
                name,
                type_params,
                params,
                return_ty,
                body,
            }),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse a type declaration: `type Name = TypeExpr`
    fn parse_type_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Type)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        self.expect(&TokenKind::Eq)?;
        let value = self.parse_type()?;

        Ok(Spanned::new(
            Item::Type(TypeDecl { name, value }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a synth declaration.
    /// Supports three forms:
    /// - Chain: `synth name = expr`
    /// - Graph: `synth name { node...; out = expr }`
    /// - Chain+Config: `synth name = expr { config... }` (desugars to graph form)
    fn parse_synth_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Synth)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();

        let body = if self.check(&TokenKind::Eq) {
            // Chain form: `synth name = expr` or `synth name = expr { config }`
            self.advance();
            let expr = self.parse_expr()?;

            // Check for optional config block after chain expression
            if self.check(&TokenKind::LBrace) {
                // Desugar: `synth S = expr { config }` -> `synth S { config...; out = expr }`
                self.advance();
                let config = self.parse_synth_config()?;
                self.expect(&TokenKind::RBrace)?;

                let mut out = expr;
                splice_mod_binding(&mut out, &config);

                SynthBody::Graph(SynthGraph {
                    nodes: config,
                    mods: Vec::new(),
                    out,
                })
            } else {
                SynthBody::Chain(expr)
            }
        } else if self.check(&TokenKind::LBrace) {
            // Graph form: `synth name { ... }`
            self.advance();
            let graph = self.parse_synth_graph()?;
            self.expect(&TokenKind::RBrace)?;
            SynthBody::Graph(graph)
        } else {
            return Err(ParseError::unexpected_token(
                vec!["=".to_string(), "{".to_string()],
                self.token_to_string(self.peek()),
                self.peek().span,
            ));
        };

        Ok(Spanned::new(
            Item::Synth(SynthDecl { name, label, body }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse synth config assignments: `name = expr` pairs.
    /// Used for the `synth = expr { config }` desugaring.
    fn parse_synth_config(&mut self) -> Result<Vec<NodeDecl>, ParseError> {
        let mut nodes = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            // Parse `name = expr` or modulation shorthand:
            // `mod = expr` / `mod name = expr`
            let name = if self.check(&TokenKind::Mod) {
                let mod_tok = self.advance().clone();
                if let TokenKind::Ident(_) = self.peek().kind {
                    let name_token = self.expect_ident()?;
                    Spanned::new(self.token_to_string(&name_token), name_token.span)
                } else {
                    Spanned::new("mod".to_string(), mod_tok.span)
                }
            } else {
                let name_token = self.expect_ident()?;
                Spanned::new(self.token_to_string(&name_token), name_token.span)
            };
            self.expect(&TokenKind::Eq)?;
            let value = self.parse_expr()?;
            nodes.push(NodeDecl { name, value });

            // Optional semicolon or comma
            if self.check(&TokenKind::Semi) || self.check(&TokenKind::Comma) {
                self.advance();
            }
        }

        Ok(nodes)
    }

    /// Parse a synth graph body.
    fn parse_synth_graph(&mut self) -> Result<SynthGraph, ParseError> {
        let mut nodes = Vec::new();
        let mut mods = Vec::new();
        let mut out = None;

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            if self.check(&TokenKind::Node) {
                self.advance();
                let name_token = self.expect_ident()?;
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;
                nodes.push(NodeDecl { name, value });
            } else if self.check(&TokenKind::Mod) {
                let mod_tok = self.advance().clone();
                let name = if let TokenKind::Ident(_) = self.peek().kind {
                    let name_token = self.expect_ident()?;
                    Spanned::new(self.token_to_string(&name_token), name_token.span)
                } else {
                    Spanned::new("mod".to_string(), mod_tok.span)
                };
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;
                mods.push(ModDecl { name, value });
            } else if self.check(&TokenKind::Out) {
                self.advance();
                self.expect(&TokenKind::Eq)?;
                out = Some(self.parse_expr()?);
            } else {
                break;
            }

            // Optional semicolon
            if self.check(&TokenKind::Semi) {
                self.advance();
            }
        }

        let out = out.ok_or_else(|| {
            ParseError::custom("synth graph requires 'out = expr'", self.peek().span)
        })?;

        Ok(SynthGraph { nodes, mods, out })
    }

    /// Parse an instrument declaration.
    fn parse_instrument_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Instrument)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        // Parameters
        let params = if self.check(&TokenKind::LParen) {
            self.parse_instrument_params()?
        } else {
            Vec::new()
        };

        self.expect(&TokenKind::LBrace)?;
        let body = self.parse_instrument_body()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Instrument(InstrumentDecl { name, params, body }),
            self.span_from(start_span, end_token.span),
        ))
    }

    fn parse_instrument_params(&mut self) -> Result<Vec<InstrumentParam>, ParseError> {
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();

        while !self.check(&TokenKind::RParen) && !self.is_at_end() {
            let name_token = self.expect_ident()?;
            let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

            // Check for constraint or default
            let (constraint, default) = if self.check(&TokenKind::Colon) {
                self.advance();
                let constraint = Some(self.parse_expr()?);
                let default = if self.check(&TokenKind::Eq) {
                    self.advance();
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                (constraint, default)
            } else if self.check(&TokenKind::Eq) {
                self.advance();
                (None, Some(self.parse_expr()?))
            } else {
                (None, None)
            };

            params.push(InstrumentParam {
                name,
                constraint,
                default,
            });

            if !self.check(&TokenKind::RParen) {
                self.expect(&TokenKind::Comma)?;
            }
        }

        self.expect(&TokenKind::RParen)?;
        Ok(params)
    }

    fn parse_instrument_body(&mut self) -> Result<InstrumentBody, ParseError> {
        let mut nodes = Vec::new();
        let mut mods = Vec::new();
        let mut lets = Vec::new();
        let mut macros = Vec::new();
        let mut out = None;

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            if self.check(&TokenKind::Node) {
                self.advance();
                let name_token = self.expect_ident()?;
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;
                nodes.push(NodeDecl { name, value });
            } else if self.check(&TokenKind::Mod) {
                let mod_tok = self.advance().clone();
                let name = if let TokenKind::Ident(_) = self.peek().kind {
                    let name_token = self.expect_ident()?;
                    Spanned::new(self.token_to_string(&name_token), name_token.span)
                } else {
                    Spanned::new("mod".to_string(), mod_tok.span)
                };
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;
                mods.push(ModDecl { name, value });
            } else if self.check(&TokenKind::Let) {
                self.advance();
                let name_token = self.expect_ident()?;
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                let ty = if self.check(&TokenKind::Colon) {
                    self.advance();
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;
                lets.push(LetDecl { name, ty, value });
            } else if self.check(&TokenKind::Out) {
                self.advance();
                self.expect(&TokenKind::Eq)?;
                out = Some(self.parse_expr()?);
            } else if self.check_ident("macro") {
                macros.push(self.parse_macro_decl()?);
            } else {
                break;
            }

            if self.check(&TokenKind::Semi) {
                self.advance();
            }
        }

        let out = out.ok_or_else(|| {
            ParseError::custom("instrument requires 'out = expr'", self.peek().span)
        })?;

        Ok(InstrumentBody {
            nodes,
            mods,
            lets,
            out,
            macros,
        })
    }

    fn parse_macro_decl(&mut self) -> Result<MacroDecl, ParseError> {
        self.advance(); // consume 'macro'
        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        // Optional parameter range
        let param_range = if self.check(&TokenKind::LParen) {
            self.advance();
            let range = self.parse_expr()?;
            self.expect(&TokenKind::RParen)?;
            Some(range)
        } else {
            None
        };

        self.expect(&TokenKind::LBrace)?;
        let mut mappings = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            // Check for arrow chain: `-> effect(...)`
            if self.check(&TokenKind::Arrow) {
                self.advance();
                let value = self.parse_expr()?;
                mappings.push(MacroMapping {
                    target: Spanned::new("_chain".to_string(), value.span),
                    value,
                });
            } else {
                let target_token = self.expect_ident()?;
                let target = Spanned::new(self.token_to_string(&target_token), target_token.span);
                self.expect(&TokenKind::Colon)?;
                let value = self.parse_expr()?;
                mappings.push(MacroMapping { target, value });
            }

            if self.check(&TokenKind::Semi) || self.check(&TokenKind::Comma) {
                self.advance();
            }
        }

        self.expect(&TokenKind::RBrace)?;
        Ok(MacroDecl {
            name,
            param_range,
            mappings,
        })
    }

    /// Parse an effect declaration.
    fn parse_effect_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Effect)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        // Optional parameters
        let params = if self.check(&TokenKind::LParen) {
            self.parse_params()?
        } else {
            Vec::new()
        };

        let body = if self.check(&TokenKind::Eq) {
            self.advance();
            EffectBody::Chain(self.parse_expr()?)
        } else {
            return Err(ParseError::unexpected_token(
                vec!["=".to_string()],
                self.token_to_string(self.peek()),
                self.peek().span,
            ));
        };

        Ok(Spanned::new(
            Item::Effect(EffectDecl { name, params, body }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a pattern declaration.
    ///
    /// Grammar: `pattern Name = pattern_expr`
    ///
    /// where `pattern_expr` is either a `{ block }` of pattern elements, or
    /// a bare pattern expression like `A >> B * 2`. The `=` is required, to
    /// match the form of `synth Name = ...`.
    fn parse_pattern_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Pattern)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();

        // `=` is optional before `{` — both `pattern p = { ... }` and `pattern p { ... }` work
        if self.check(&TokenKind::Eq) {
            self.advance();
        }

        let (body, end_span) = if self.check(&TokenKind::LBrace) {
            self.advance();
            let body = self.parse_pattern_body()?;
            let end = self.expect(&TokenKind::RBrace)?;
            (body, end.span)
        } else {
            let elem = self.parse_pattern_element()?;
            let span = elem.span;
            (vec![elem], span)
        };

        Ok(Spanned::new(
            Item::Pattern(PatternDecl { name, label, body }),
            self.span_from(start_span, end_span),
        ))
    }

    fn parse_pattern_body(&mut self) -> Result<Vec<Spanned<PatternElement>>, ParseError> {
        let mut elements = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let element = self.parse_pattern_element()?;
            elements.push(element);
        }

        // Flatten into sequence if needed
        if elements.len() == 1 {
            Ok(elements)
        } else {
            // Wrap in sequence
            let span = if elements.is_empty() {
                self.peek().span
            } else {
                self.span_from(elements.first().unwrap().span, elements.last().unwrap().span)
            };
            Ok(vec![Spanned::new(PatternElement::Sequence(elements), span)])
        }
    }

    fn parse_pattern_element(&mut self) -> Result<Spanned<PatternElement>, ParseError> {
        let start_span = self.peek().span;

        // Parse primary element, then any repetition (`* N`) on it.
        // Repetition binds tighter than `>>` so `A >> B * 2` = `A >> (B * 2)`.
        let mut left = self.parse_pattern_repeat()?;

        // Check for sequence operator >>
        while self.check(&TokenKind::DoubleGt) {
            self.advance();
            let right = self.parse_pattern_repeat()?;

            // Flatten sequences
            let elements = match left.node {
                PatternElement::Sequence(mut seq) => {
                    seq.push(right);
                    seq
                }
                _ => vec![left, right],
            };

            let span = self.span_from(start_span, elements.last().unwrap().span);
            left = Spanned::new(PatternElement::Sequence(elements), span);
        }

        // Check for parallel operator +
        if self.check(&TokenKind::Plus) {
            self.advance();
            let right = self.parse_pattern_element()?;

            let elements = match left.node {
                PatternElement::Parallel(mut par) => {
                    par.push(right);
                    par
                }
                _ => vec![left, right],
            };

            let span = self.span_from(start_span, elements.last().unwrap().span);
            left = Spanned::new(PatternElement::Parallel(elements), span);
        }

        // Check for pipeline |>
        //
        // Parse the transform at Precedence::Power (> Pipe) so the parser stops
        // before consuming a subsequent |>, letting the while-loop handle each
        // transform independently.  Without this, `p |> t1 |> t2` would be parsed
        // as `p |> (t1 |> t2)` because parse_expr() greedily consumes the whole
        // pipe chain, and the expression-level |> handler returns only the
        // rightmost transform (t2), silently discarding t1.
        while self.check(&TokenKind::PipeGt) {
            self.advance();
            let transform = self.parse_expr_with_precedence(expr::Precedence::Power)?;
            let span = self.span_from(start_span, transform.span);
            left = Spanned::new(
                PatternElement::Pipeline(Box::new(left), transform),
                span,
            );
        }

        Ok(left)
    }

    /// Parse a pattern primary with an optional trailing `* INT` repetition.
    ///
    /// `riff * 4` inlines four copies of `riff` end-to-end. Chains like
    /// `riff * 2 * 3` apply right-to-left as you'd expect (= 6 copies).
    fn parse_pattern_repeat(&mut self) -> Result<Spanned<PatternElement>, ParseError> {
        let mut elem = self.parse_pattern_primary()?;
        while self.check(&TokenKind::Star) {
            let star_span = self.peek().span;
            self.advance();
            let count_token = self.advance().clone();
            let count = match count_token.kind {
                TokenKind::Integer(n) if n > 0 => n as u32,
                TokenKind::Integer(n) => {
                    return Err(ParseError::unexpected_token(
                        vec!["positive integer".to_string()],
                        format!("{}", n),
                        count_token.span,
                    ));
                }
                _ => {
                    return Err(ParseError::unexpected_token(
                        vec!["positive integer".to_string()],
                        self.token_to_string(&count_token),
                        count_token.span,
                    ));
                }
            };
            let span = self.span_from(elem.span, star_span);
            elem = Spanned::new(PatternElement::Repeat(Box::new(elem), count), span);
        }
        Ok(elem)
    }

    fn parse_pattern_primary(&mut self) -> Result<Spanned<PatternElement>, ParseError> {
        let start_span = self.peek().span;

        // Parentheses give a pattern element an explicit scope. This is
        // especially important for note-local pipelines inside a sequence:
        // `(C4:4 |> bend(...)) >> D4:4` must not parse as a transform over the
        // whole `C4 >> D4` sequence. The grouping is syntactic only, so the AST
        // can return the inner element with an expanded span.
        if self.check(&TokenKind::LParen) {
            self.advance();
            let mut grouped = self.parse_pattern_element()?;
            let end = self.expect(&TokenKind::RParen)?;
            grouped.span = self.span_from(start_span, end.span);
            return Ok(grouped);
        }

        // Check for chord: [C4 E4 G4]:duration
        if self.check(&TokenKind::LBracket) {
            return self.parse_chord();
        }

        // Check for rest: r:duration
        if self.check_ident("r") {
            self.advance();
            if self.check(&TokenKind::Colon) {
                self.advance();
                let duration = self.parse_pattern_duration()?;
                return Ok(Spanned::new(
                    PatternElement::Rest(duration),
                    self.span_from(start_span, self.previous().span),
                ));
            }
            return Ok(Spanned::new(
                PatternElement::Rest(Spanned::new(
                    Expr::Ratio { num: 1, denom: 4 },
                    start_span,
                )),
                start_span,
            ));
        }

        // Check for pitch: C4:duration
        if let TokenKind::Pitch { .. } = &self.peek().kind {
            return self.parse_note();
        }

        // Check for pattern reference
        if let TokenKind::Ident(name) = &self.peek().kind {
            let name = name.clone();
            let name_span = self.peek().span;
            self.advance();

            // Check if this is a note-like expression
            if self.check(&TokenKind::Colon) {
                // Could be note with identifier pitch
                self.advance();
                let duration = self.parse_pattern_duration()?;
                let attributes = if self.check(&TokenKind::LParen) {
                    self.parse_note_attributes()?
                } else {
                    Vec::new()
                };
                return Ok(Spanned::new(
                    PatternElement::Note(NoteExpr {
                        pitch: Spanned::new(Expr::Ident(name), name_span),
                        duration,
                        attributes,
                    }),
                    self.span_from(start_span, self.previous().span),
                ));
            }

            return Ok(Spanned::new(
                PatternElement::PatternRef(Spanned::new(name, name_span)),
                name_span,
            ));
        }

        Err(ParseError::unexpected_token(
            vec!["note".to_string(), "chord".to_string(), "rest".to_string()],
            self.token_to_string(self.peek()),
            start_span,
        ))
    }

    fn parse_note(&mut self) -> Result<Spanned<PatternElement>, ParseError> {
        let start_span = self.peek().span;
        let pitch = {
            let token = self.peek().clone();
            match &token.kind {
                TokenKind::Pitch { note, accidental, octave } => {
                    let expr = Expr::Pitch {
                        note: *note,
                        accidental: *accidental,
                        octave: *octave,
                    };
                    self.advance();
                    Spanned::new(expr, token.span)
                }
                _ => return Err(ParseError::unexpected_token(
                    vec!["pitch".to_string()],
                    self.token_to_string(self.peek()),
                    start_span,
                )),
            }
        };

        // Expect duration after colon
        let duration = if self.check(&TokenKind::Colon) {
            self.advance();
            self.parse_pattern_duration()?
        } else {
            // Default duration
            Spanned::new(Expr::Ratio { num: 1, denom: 4 }, start_span)
        };

        // Optional attributes
        let attributes = if self.check(&TokenKind::LParen) {
            self.parse_note_attributes()?
        } else {
            Vec::new()
        };

        Ok(Spanned::new(
            PatternElement::Note(NoteExpr {
                pitch,
                duration,
                attributes,
            }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    fn parse_chord(&mut self) -> Result<Spanned<PatternElement>, ParseError> {
        let start_span = self.peek().span;
        self.expect(&TokenKind::LBracket)?;

        let mut pitches = Vec::new();
        while !self.check(&TokenKind::RBracket) && !self.is_at_end() {
            pitches.push(self.parse_expr()?);
            // Space-separated in chords
        }
        self.expect(&TokenKind::RBracket)?;

        // Duration after colon
        let duration = if self.check(&TokenKind::Colon) {
            self.advance();
            self.parse_pattern_duration()?
        } else {
            Spanned::new(Expr::Ratio { num: 1, denom: 4 }, start_span)
        };

        // Optional attributes
        let attributes = if self.check(&TokenKind::LParen) {
            self.parse_note_attributes()?
        } else {
            Vec::new()
        };

        Ok(Spanned::new(
            PatternElement::Chord(ChordExpr {
                pitches,
                duration,
                attributes,
            }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    fn parse_note_attributes(
        &mut self,
    ) -> Result<Vec<Field>, ParseError> {
        self.expect(&TokenKind::LParen)?;
        let mut attrs = Vec::new();

        while !self.check(&TokenKind::RParen) && !self.is_at_end() {
            let name_token = self.expect_ident()?;
            let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
            self.expect(&TokenKind::Colon)?;
            let value = self.parse_expr()?;
            attrs.push((name, value));

            if !self.check(&TokenKind::RParen) {
                self.expect(&TokenKind::Comma)?;
            }
        }

        self.expect(&TokenKind::RParen)?;
        Ok(attrs)
    }

    /// Parse a drums declaration.
    fn parse_drums_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Drums)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();

        // Optional grid size: [16]
        let grid = if self.check(&TokenKind::LBracket) {
            self.advance();
            let grid_expr = self.parse_expr()?;
            self.expect(&TokenKind::RBracket)?;
            Some(grid_expr)
        } else {
            None
        };

        self.expect(&TokenKind::LBrace)?;
        let lines = self.parse_drum_lines()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Drums(DrumsDecl { name, label, grid, lines }),
            self.span_from(start_span, end_token.span),
        ))
    }

    fn parse_drum_lines(&mut self) -> Result<Vec<DrumLine>, ParseError> {
        let mut lines = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            if self.check(&TokenKind::RBrace) {
                break;
            }

            let instrument_token = self.expect_ident()?;
            let instrument =
                Spanned::new(self.token_to_string(&instrument_token), instrument_token.span);

            self.expect(&TokenKind::Colon)?;

            // Parse the pattern string (sequence of x, ., X, o, etc.)
            let mut pattern = String::new();
            let pattern_start = self.peek().span;

            while !self.is_at_end() && !self.check(&TokenKind::RBrace) {
                let token = self.peek().clone();
                match &token.kind {
                    TokenKind::Ident(s) if s.chars().all(|c| matches!(c, 'x' | 'X' | 'o' | 'O')) => {
                        pattern.push_str(s);
                        self.advance();
                    }
                    TokenKind::Dot => {
                        pattern.push('.');
                        self.advance();
                    }
                    _ => break,
                }

                // Handle whitespace between triggers (space-separated)
                if self.peek().preceded_by_whitespace
                    && self.peek().span.start.line == pattern_start.start.line
                {
                    pattern.push(' ');
                }

                // Check for newline
                if self.peek().span.start.line > pattern_start.start.line {
                    break;
                }
            }

            lines.push(DrumLine {
                instrument,
                pattern: Spanned::new(pattern.trim().to_string(), pattern_start),
            });
        }

        Ok(lines)
    }

    /// Parse a track declaration.
    fn parse_track_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Track)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();

        self.expect(&TokenKind::LBrace)?;

        // Parse: instrument plays pattern [-> effects | fx = effects]
        let instrument = self.parse_expr()?;
        self.expect(&TokenKind::Plays)?;
        let (pattern, clips) = if self.at_clip_list() {
            let (span, clips) = self.parse_clip_list(&name.node)?;
            (Spanned::new(Expr::Array(Vec::new()), span), Some(clips))
        } else {
            // Stop before Arrow so `->` is left for effects parsing below.
            (self.parse_expr_with_precedence(crate::parser::expr::Precedence::Sequence)?, None)
        };

        // Effects can be specified either:
        // 1. With -> on the same line: instrument plays pattern -> effects
        // 2. With fx = on the next line: fx = effects
        let effects = if self.check(&TokenKind::Arrow) {
            self.advance();
            Some(self.parse_expr()?)
        } else if self.check_ident("fx") || self.check_ident("effects") {
            // fx = effects syntax (on a new line)
            self.advance(); // consume fx/effects
            self.expect(&TokenKind::Eq)?;
            Some(self.parse_expr()?)
        } else {
            None
        };

        let settings = self.parse_settings()?;
        self.check_track_settings(&name.node, &settings);

        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Track(TrackDecl {
                name,
                label,
                body: TrackBody {
                    instrument,
                    pattern,
                    clips,
                    effects,
                },
                settings,
            }),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse a section declaration.
    fn parse_section_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Section)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();

        // Optional time spec: [duration @ tempo]
        let time_spec = if self.check(&TokenKind::LBracket) {
            self.advance();
            let duration = self.parse_expr()?;
            self.expect(&TokenKind::AtSign)?;
            let tempo = self.parse_expr()?;
            self.expect(&TokenKind::RBracket)?;
            Some(TimeSpec { duration, tempo })
        } else {
            None
        };

        self.expect(&TokenKind::LBrace)?;
        let body = self.parse_section_body()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Section(SectionDecl {
                name,
                label,
                time_spec,
                body,
            }),
            self.span_from(start_span, end_token.span),
        ))
    }

    fn parse_section_body(&mut self) -> Result<SectionBody, ParseError> {
        let mut ctx = Vec::new();
        let mut content = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            if self.check(&TokenKind::Ctx) {
                // Parse ctx declaration
                self.advance();
                let name_token = self.expect_ident()?;
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;

                let transition = if self.check(&TokenKind::Arrow) {
                    self.advance();
                    let target = self.parse_expr()?;
                    self.expect(&TokenKind::Over)?;
                    let duration = self.parse_expr()?;
                    let easing = if !self.check(&TokenKind::Ctx)
                        && !self.check(&TokenKind::RBrace)
                        && !self.is_at_end()
                    {
                        if let TokenKind::Ident(_) = &self.peek().kind {
                            Some(self.parse_expr()?)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    Some(CtxTransition {
                        target,
                        duration,
                        easing,
                    })
                } else {
                    None
                };

                ctx.push(CtxDecl {
                    name,
                    value,
                    transition,
                });
            } else {
                content.push(self.parse_expr()?);
            }

            if self.check(&TokenKind::Semi) {
                self.advance();
            }
        }

        Ok(SectionBody { ctx, content })
    }

    /// Parse a song declaration.
    fn parse_song_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Song)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();

        self.expect(&TokenKind::LBrace)?;
        let body = self.parse_song_body()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Song(SongDecl { name, label, body }),
            self.span_from(start_span, end_token.span),
        ))
    }

    fn parse_song_body(&mut self) -> Result<SongBody, ParseError> {
        let mut ctx = Vec::new();
        let mut sections = Vec::new();
        let mut structure = None;
        let mut inline_structure_items: Vec<Spanned<Expr>> = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            if self.check(&TokenKind::Ctx) {
                // Parse ctx declaration
                self.advance();
                let name_token = self.expect_ident()?;
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;

                let transition = if self.check(&TokenKind::Arrow) {
                    self.advance();
                    let target = self.parse_expr()?;
                    self.expect(&TokenKind::Over)?;
                    let duration = self.parse_expr()?;
                    let easing = if !self.check(&TokenKind::Ctx)
                        && !self.check(&TokenKind::Section)
                        && !self.check_ident("structure")
                        && !self.check(&TokenKind::RBrace)
                    {
                        if let TokenKind::Ident(_) = &self.peek().kind {
                            Some(self.parse_expr()?)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    Some(CtxTransition {
                        target,
                        duration,
                        easing,
                    })
                } else {
                    None
                };

                ctx.push(CtxDecl {
                    name,
                    value,
                    transition,
                });
            } else if self.check(&TokenKind::Section) {
                sections.push(self.parse_section_decl()?);
            } else if self.check_ident("structure") {
                self.advance();
                self.expect(&TokenKind::LBrace)?;
                structure = Some(self.parse_expr()?);
                self.expect(&TokenKind::RBrace)?;
            } else if self.check(&TokenKind::Semi) {
                // Allow empty separators inside song bodies.
                self.advance();
            } else {
                // Song shorthand: allow direct section refs/expressions, e.g.
                // `song s { intro main main }`, as an implicit structure list.
                inline_structure_items.push(self.parse_expr()?);
            }

            if self.check(&TokenKind::Semi) {
                self.advance();
            }
        }

        if !inline_structure_items.is_empty() {
            let first_span = inline_structure_items.first().map(|e| e.span).unwrap();
            let last_span = inline_structure_items.last().map(|e| e.span).unwrap();

            let implicit_structure = if inline_structure_items.len() == 1 {
                inline_structure_items.pop().unwrap()
            } else {
                Spanned::new(
                    Expr::Array(inline_structure_items),
                    self.span_from(first_span, last_span),
                )
            };

            structure = match structure {
                Some(explicit) => {
                    let span = self.span_from(explicit.span, implicit_structure.span);
                    Some(Spanned::new(
                        Expr::Array(vec![explicit, implicit_structure]),
                        span,
                    ))
                }
                None => Some(implicit_structure),
            };
        }

        Ok(SongBody {
            ctx,
            sections,
            structure,
        })
    }

    /// Parse a piece declaration.
    fn parse_piece_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Piece)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        self.expect(&TokenKind::LBrace)?;
        let body = self.parse_expr()?;
        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Piece(PieceDecl { name, body }),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse an audio declaration.
    fn parse_audio_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Audio)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        self.expect(&TokenKind::Eq)?;
        let value = self.parse_expr()?;

        Ok(Spanned::new(
            Item::Audio(AudioDecl { name, value }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a sample declaration.
    fn parse_sample_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Sample)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

        self.expect(&TokenKind::Eq)?;
        let source = self.parse_expr()?;

        Ok(Spanned::new(
            Item::Sample(SampleDecl { name, source }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a duck declaration.
    fn parse_duck_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Duck)?;
        let start_span = start_token.span;

        self.expect(&TokenKind::LBrace)?;

        let mut trigger = None;
        let mut target = None;
        let mut amount = None;
        let mut attack = None;
        let mut release = None;

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let key_token = self.expect_ident()?;
            let key = self.token_to_string(&key_token);
            self.expect(&TokenKind::Colon)?;
            let value = self.parse_expr()?;

            match key.as_str() {
                "trigger" => trigger = Some(value),
                "target" => target = Some(value),
                "amount" => amount = Some(value),
                "attack" => attack = Some(value),
                "release" => release = Some(value),
                _ => {}
            }

            if self.check(&TokenKind::Semi) || self.check(&TokenKind::Comma) {
                self.advance();
            }
        }

        let end_token = self.expect(&TokenKind::RBrace)?;

        let trigger = trigger.ok_or_else(|| {
            ParseError::custom("duck requires 'trigger'", start_span)
        })?;
        let target = target.ok_or_else(|| {
            ParseError::custom("duck requires 'target'", start_span)
        })?;
        let amount = amount.ok_or_else(|| {
            ParseError::custom("duck requires 'amount'", start_span)
        })?;

        Ok(Spanned::new(
            Item::Duck(DuckDecl {
                trigger,
                target,
                amount,
                attack,
                release,
            }),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse a bus declaration.
    fn parse_bus_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Bus)?;
        let start_span = start_token.span;

        let name_token = self.expect_ident()?;
        let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
        let label = self.parse_decl_label();

        self.expect(&TokenKind::LBrace)?;

        // Parse inputs: [...] — stop before any `->` so the FX chain isn't
        // greedily absorbed into the inputs expression. Same pattern as
        // `parse_master_decl` uses for its mix expression.
        self.expect_ident_str("inputs")?;
        self.expect(&TokenKind::Colon)?;
        let inputs = self.parse_expr_with_precedence(
            crate::parser::expr::Precedence::Sequence,
        )?;

        // Optional effects chain
        let effects = if self.check(&TokenKind::Arrow) {
            self.advance();
            Some(self.parse_expr()?)
        } else {
            None
        };

        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Bus(BusDecl {
                name,
                label,
                inputs,
                effects,
            }),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse a master declaration.
    fn parse_master_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Master)?;
        let start_span = start_token.span;

        self.expect(&TokenKind::LBrace)?;

        // Parse mix [...] — stop before any `->` so the FX chain isn't
        // greedily absorbed into the mix expression. Matches how
        // `parse_track_decl` parses `instrument plays pattern` then peeks
        // for the FX arrow separately.
        let mix = self.parse_expr_with_precedence(
            crate::parser::expr::Precedence::Sequence,
        )?;

        // Optional effects chain
        let effects = if self.check(&TokenKind::Arrow) {
            self.advance();
            Some(self.parse_expr()?)
        } else {
            None
        };

        let end_token = self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Master(MasterDecl { mix, effects }),
            self.span_from(start_span, end_token.span),
        ))
    }

    /// Parse an import declaration: `import { ... } from "path"`
    fn parse_import_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Import)?;
        let start_span = start_token.span;

        self.expect(&TokenKind::LBrace)?;
        let items = self.parse_import_items()?;
        self.expect(&TokenKind::RBrace)?;

        self.expect(&TokenKind::From)?;
        let path_token = self.expect_string()?;
        let path_str = self.string_token_content(&path_token);
        let path = Spanned::new(path_str, path_token.span);

        Ok(Spanned::new(
            Item::Import(ImportDecl { path, items }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    /// Parse a from-import declaration: `from "path" import { ... }`
    fn parse_from_import_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::From)?;
        let start_span = start_token.span;

        let path_token = self.expect_string()?;
        let path_str = self.string_token_content(&path_token);
        let path = Spanned::new(path_str, path_token.span);

        self.expect(&TokenKind::Import)?;
        self.expect(&TokenKind::LBrace)?;
        let items = self.parse_import_items()?;
        self.expect(&TokenKind::RBrace)?;

        Ok(Spanned::new(
            Item::Import(ImportDecl { path, items }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    fn parse_import_items(&mut self) -> Result<Vec<ImportItem>, ParseError> {
        let mut items = Vec::new();

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let name_token = self.expect_ident()?;
            let name = Spanned::new(self.token_to_string(&name_token), name_token.span);

            let alias = if self.check(&TokenKind::As) {
                self.advance();
                let alias_token = self.expect_ident()?;
                Some(Spanned::new(
                    self.token_to_string(&alias_token),
                    alias_token.span,
                ))
            } else {
                None
            };

            items.push(ImportItem { name, alias });

            if !self.check(&TokenKind::RBrace) {
                self.expect(&TokenKind::Comma)?;
            }
        }

        Ok(items)
    }

    /// Parse an export declaration.
    fn parse_export_decl(&mut self) -> Result<Spanned<Item>, ParseError> {
        let start_token = self.expect(&TokenKind::Export)?;
        let start_span = start_token.span;

        let mut items = Vec::new();

        // Check for `export master`
        if self.check(&TokenKind::Master) {
            self.advance();
            items.push(ExportItem::Master);
        } else {
            // export [kind] name
            let first_token = self.advance();
            let first = self.token_to_string(&first_token);

            // Check if this is a kind keyword
            if matches!(
                first_token.kind,
                TokenKind::Song
                    | TokenKind::Synth
                    | TokenKind::Pattern
                    | TokenKind::Track
                    | TokenKind::Instrument
                    | TokenKind::Effect
            ) {
                let name_token = self.expect_ident()?;
                let name = Spanned::new(self.token_to_string(&name_token), name_token.span);
                items.push(ExportItem::Named {
                    kind: Some(Spanned::new(first, first_token.span)),
                    name,
                });
            } else {
                items.push(ExportItem::Named {
                    kind: None,
                    name: Spanned::new(first, first_token.span),
                });
            }
        }

        Ok(Spanned::new(
            Item::Export(ExportDecl { items }),
            self.span_from(start_span, self.previous().span),
        ))
    }

    // =========================================================================
    // Utility methods
    // =========================================================================

    /// Parse block contents (after opening brace, before closing brace).
    fn parse_block_contents(&mut self) -> Result<Spanned<Expr>, ParseError> {
        let start_span = self.peek().span;
        let mut statements = Vec::new();
        let mut result = None;

        while !self.check(&TokenKind::RBrace) && !self.is_at_end() {
            let item = self.parse_item()?;

            if self.check(&TokenKind::RBrace) {
                if let Item::Expr(expr) = item.node {
                    result = Some(Box::new(expr));
                } else {
                    statements.push(item);
                }
            } else {
                statements.push(item);
                if self.check(&TokenKind::Semi) {
                    self.advance();
                }
            }
        }

        let end_span = self.peek().span;
        Ok(Spanned::new(
            Expr::Block { statements, result },
            self.span_from(start_span, end_span),
        ))
    }

    /// Peek at the current token.
    pub fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or_else(|| {
            self.tokens.last().expect("token stream should have EOF")
        })
    }

    /// Peek at a future token.
    pub fn peek_nth(&self, n: usize) -> Option<&Token> {
        self.tokens.get(self.pos + n)
    }

    /// Get the previous token.
    pub fn previous(&self) -> &Token {
        self.tokens
            .get(self.pos.saturating_sub(1))
            .unwrap_or_else(|| self.peek())
    }

    /// Advance to the next token, returning the current one.
    pub fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if !self.is_at_end() {
            self.pos += 1;
        }
        token
    }

    /// Check if we've reached the end of the token stream.
    pub fn is_at_end(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    /// Check if the current token matches a kind.
    pub fn check(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.peek().kind) == std::mem::discriminant(kind)
    }

    /// Check if the current token is a specific identifier.
    pub fn check_ident(&self, name: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(s) if s == name)
    }

    /// Check if the current token starts an item.
    fn check_item_start(&self) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(word) if self.at_vocal_declaration(word)) || matches!(
            self.peek().kind,
            TokenKind::Const
                | TokenKind::Let
                | TokenKind::Var
                | TokenKind::Ctx
                | TokenKind::Fn
                | TokenKind::Type
                | TokenKind::Synth
                | TokenKind::Instrument
                | TokenKind::Effect
                | TokenKind::Pattern
                | TokenKind::Drums
                | TokenKind::Track
                | TokenKind::Section
                | TokenKind::Song
                | TokenKind::Piece
                | TokenKind::Audio
                | TokenKind::Sample
                | TokenKind::Duck
                | TokenKind::Bus
                | TokenKind::Master
                | TokenKind::Import
                | TokenKind::From
                | TokenKind::Export
        )
    }

    /// Expect a token of a specific kind.
    pub fn expect(&mut self, kind: &TokenKind) -> Result<Token, ParseError> {
        if self.check(kind) {
            Ok(self.advance())
        } else {
            Err(ParseError::unexpected_token(
                vec![format!("'{}'", kind)],  // Display, not Debug — e.g. "'='" not "Eq"
                self.token_to_string(self.peek()),
                self.peek().span,
            ))
        }
    }

    /// Expect an identifier token.
    pub fn expect_ident(&mut self) -> Result<Token, ParseError> {
        if matches!(self.peek().kind, TokenKind::Ident(_)) {
            Ok(self.advance())
        } else {
            Err(self.expected_identifier())
        }
    }

    /// The error for a next token that is not the name it should be. A
    /// keyword there is most often meant as a name, so the error says that the
    /// word is taken and gives another one.
    pub(crate) fn expected_identifier(&self) -> ParseError {
        let token = self.peek();
        let found = self.token_to_string(token);
        let mut error = ParseError::unexpected_token(vec!["identifier".to_string()], found.clone(), token.span);
        if token.kind.is_keyword() {
            let other = crate::lexer::keywords::other_name(&found);
            error.message = format!("`{found}` is a keyword; use another name, such as `{other}`");
        }
        error
    }

    /// Read the optional name string after a declaration's identifier:
    /// `track lead_vocal "Lead Vocal" { … }`.
    fn parse_decl_label(&mut self) -> Option<Spanned<String>> {
        if let TokenKind::String(label) = &self.peek().kind {
            let label = label.clone();
            let token = self.advance();
            Some(Spanned::new(label, token.span))
        } else {
            None
        }
    }

    /// Expect a specific identifier.
    pub fn expect_ident_str(&mut self, name: &str) -> Result<Token, ParseError> {
        if self.check_ident(name) {
            Ok(self.advance())
        } else {
            Err(ParseError::unexpected_token(
                vec![format!("'{}'", name)],
                self.token_to_string(self.peek()),
                self.peek().span,
            ))
        }
    }

    /// Expect a string token.
    pub fn expect_string(&mut self) -> Result<Token, ParseError> {
        if matches!(self.peek().kind, TokenKind::String(_)) {
            Ok(self.advance())
        } else {
            Err(ParseError::unexpected_token(
                vec!["string".to_string()],
                self.token_to_string(self.peek()),
                self.peek().span,
            ))
        }
    }

    /// Extract the raw string content from a `String(_)` token (without quotes).
    pub fn string_token_content(&self, token: &Token) -> String {
        if let TokenKind::String(s) = &token.kind {
            s.clone()
        } else {
            self.token_to_string(token)
        }
    }

    /// Convert a token to its string representation.
    pub fn token_to_string(&self, token: &Token) -> String {
        // Use Display (not Debug) for all token kinds so "expected '=', found 'fn'"
        // appears instead of "expected Eq, found Fn".
        format!("{}", token.kind)
    }

    /// Create a span from start to end.
    pub fn span_from(&self, start: Span, end: Span) -> Span {
        Span::new(start.start, end.end)
    }


    /// Synchronize after an error by skipping to a recovery point.
    fn synchronize(&mut self) {
        self.advance();

        while !self.is_at_end() {
            // Recover at statement boundaries
            if matches!(self.previous().kind, TokenKind::Semi | TokenKind::RBrace) {
                return;
            }

            // Recover at declaration keywords
            if self.check_item_start() {
                return;
            }

            self.advance();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> ParseResult<Program> {
        Parser::parse(source)
    }

    #[test]
    fn test_const_decl() {
        let result = parse("const BPM = 120");
        assert!(result.is_ok());
        assert_eq!(result.ast.unwrap().items.len(), 1);
    }

    #[test]
    fn test_let_decl() {
        let result = parse("let x = 42");
        assert!(result.is_ok());
    }

    #[test]
    fn test_let_with_type() {
        let result = parse("let x: int = 42");
        assert!(result.is_ok());
    }

    #[test]
    fn test_fn_decl() {
        let result = parse("fn add(a: int, b: int) -> int { a + b }");
        assert!(result.is_ok());
    }

    #[test]
    fn a_declaration_can_carry_the_name_a_person_gave_it() {
        let source = r#"
synth warm_pad "Warm Pad" = saw(@pitch)
pattern chords "Verse chords" = { C4:4 }
drums beat "Main beat" [4] {
  kick: x . . .
}
track lead_vocal "Lead Vocal" { warm_pad plays chords }
bus drum_bus "Drum Bus" { inputs: [lead_vocal] }
section verse "Verse 1" { lead_vocal:4bars }
"#;
        let program = parse(source).ast.expect("the labelled declarations parse");
        let labels: Vec<Option<String>> = program.items.iter().map(|item| match &item.node {
            Item::Synth(d) => d.label.as_ref().map(|l| l.node.clone()),
            Item::Pattern(d) => d.label.as_ref().map(|l| l.node.clone()),
            Item::Drums(d) => d.label.as_ref().map(|l| l.node.clone()),
            Item::Track(d) => d.label.as_ref().map(|l| l.node.clone()),
            Item::Bus(d) => d.label.as_ref().map(|l| l.node.clone()),
            Item::Section(d) => d.label.as_ref().map(|l| l.node.clone()),
            _ => None,
        }).collect();
        assert_eq!(labels, ["Warm Pad", "Verse chords", "Main beat", "Lead Vocal", "Drum Bus", "Verse 1"].map(|l| Some(l.to_string())));
    }

    #[test]
    fn a_declaration_without_a_name_string_has_no_label() {
        let program = parse("track lead { saw plays p }").ast.expect("parses");
        let Item::Track(track) = &program.items[0].node else { panic!("not a track") };
        assert!(track.label.is_none());
    }

    #[test]
    fn test_synth_chain() {
        let result = parse("synth lead = saw -> lpf(freq: 1200)");
        assert!(result.is_ok());
    }

    #[test]
    fn comments_inside_expressions_are_ignored() {
        for source in [
            // The DAW marks its sound-effect rack with this comment.
            "synth lead = saw(@pitch) -> adsr(0.01, 0.2, 0.6, 0.3) /* lovelace:sound-effects */ -> drive(0.3, 1)",
            "synth lead = saw(@pitch) /* a */ -> /* b */ lpf(/* c */ 800, 0.5 /* d */)",
            "synth lead = saw(@pitch) // tone\n  -> lpf(800, 0.5)",
            "pattern p = { C4:1/4 /* rest */ >> E4:1/4 }",
        ] {
            let result = parse(source);
            assert!(result.is_ok(), "{source:?} failed: {:?}", result.errors);
        }
    }

    #[test]
    fn test_pattern() {
        let result = parse("pattern melody = { C4:1/4 >> E4:1/4 >> G4:1/2 }");
        assert!(result.is_ok());
    }

    #[test]
    fn test_track() {
        let result = parse("track main { lead plays melody }");
        assert!(result.is_ok());
    }

    #[test]
    fn test_track_with_effects() {
        let result = parse("track main { lead plays melody -> reverb(size: 0.3) }");
        assert!(result.is_ok());
    }

    #[test]
    fn test_import() {
        let result = parse(r#"from "std/osc" import { saw, sine }"#);
        assert!(result.is_ok());
    }

    #[test]
    fn test_export() {
        let result = parse("export song my_song");
        assert!(result.is_ok());
    }

    #[test]
    fn test_drums() {
        let result = parse(
            r#"drums beat [8] {
                kick: x . . . x . . .
                snare: . . x . . . x .
            }"#,
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_bus() {
        let result = parse(
            r#"bus bass_bus {
                inputs: [bass_track]
                -> compress(ratio: 4)
            }"#,
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_ctx_transition() {
        let result = parse("ctx tempo = 100 -> 150 over 8bars ease_in");
        assert!(result.is_ok());
    }

    #[test]
    fn test_multiple_items() {
        let result = parse(
            r#"
            const BPM = 120
            synth lead = saw
            pattern melody = { C4:1/4 }
            "#,
        );
        assert!(result.is_ok());
        assert_eq!(result.ast.unwrap().items.len(), 3);
    }

    #[test]
    fn test_error_recovery() {
        // This has an error (unclosed brace) but should still parse other items
        let result = parse(
            r#"
            const BPM = 120
            fn broken( { }
            const KEY = C major
            "#,
        );
        assert!(result.has_errors());
        // Should still have parsed some items
        assert!(result.ast.is_some());
    }

    #[test]
    fn test_song_shorthand_single_section_ref() {
        let result = parse(
            r#"
            section main { lead_track }
            song demo { main }
            "#,
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_song_shorthand_repeated_section_refs() {
        let result = parse(
            r#"
            section s { bass_track }
            song demo { s s s s }
            "#,
        );
        assert!(result.is_ok());

        let ast = result.ast.unwrap();
        let song_item = ast.items.iter().find_map(|item| match &item.node {
            Item::Song(song) => Some(song),
            _ => None,
        }).expect("expected song declaration");

        let structure = song_item.body.structure.as_ref().expect("expected implicit structure");
        match &structure.node {
            Expr::Array(items) => assert_eq!(items.len(), 4),
            _ => panic!("expected implicit structure list to lower as array"),
        }
    }
}
