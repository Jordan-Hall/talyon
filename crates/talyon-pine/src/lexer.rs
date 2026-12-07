//! Indentation-aware lexer for Pine Script v4 / v5 / v6.

use crate::ast::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Structural
    Newline,
    Indent,
    Dedent,
    Eof,

    // Literals
    Number(f64),
    Str(String),
    Color(String),
    Ident(String),

    // Keywords
    If,
    Else,
    For,
    To,
    By,
    In,
    While,
    Switch,
    Var,
    VarIp,
    And,
    Or,
    Not,
    True,
    False,
    Na,
    Break,
    Continue,
    Import,
    Export,
    Type,
    Method,

    // Operators & punctuation
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    ColonEq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    FatArrow,
    Question,
    Colon,
    Comma,
    Dot,
    LParen,
    RParen,
    LBracket,
    RBracket,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LexOutput {
    pub version: u8,
    pub tokens: Vec<Token>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LexError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

pub fn lex(source: &str) -> Result<LexOutput, LexError> {
    let mut version: u8 = 5;
    let mut tokens: Vec<Token> = Vec::new();
    let mut indent_stack: Vec<usize> = vec![0];
    let mut bracket_depth: i32 = 0;

    let lines: Vec<&str> = source.lines().collect();
    for (line_idx, raw_line) in lines.iter().enumerate() {
        let line_no = line_idx + 1;
        let trimmed_start = raw_line.trim_start();
        if let Some(rest) = trimmed_start.strip_prefix("//@version") {
            let v_str = rest.trim_start_matches('=').trim();
            if let Ok(v) = v_str.parse::<u8>() {
                version = v;
            }
            continue;
        }

        // Measure indentation (tab = 4 spaces).
        let mut indent: usize = 0;
        let bytes = raw_line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b' ' => {
                    indent += 1;
                    i += 1;
                }
                b'\t' => {
                    indent += 4;
                    i += 1;
                }
                _ => break,
            }
        }

        // Skip blank or comment-only lines.
        if i >= bytes.len() || (bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/')) {
            continue;
        }

        // Handle indentation changes only outside ()/[] and not on line continuations.
        if bracket_depth == 0 {
            let cur_indent = *indent_stack.last().unwrap_or(&0);
            // Pine line continuation: if previous non-newline token ends with an operator or comma,
            // or if this line starts with an operator (e.g. `?` `:` `and` `or` `+`), treat as continuation.
            let prev_continues = tokens.last().is_some_and(|t| {
                matches!(
                    t.kind,
                    TokenKind::Plus
                        | TokenKind::Minus
                        | TokenKind::Star
                        | TokenKind::Slash
                        | TokenKind::Percent
                        | TokenKind::And
                        | TokenKind::Or
                        | TokenKind::Question
                        | TokenKind::Colon
                        | TokenKind::Comma
                        | TokenKind::Eq
                        | TokenKind::ColonEq
                        | TokenKind::EqEq
                        | TokenKind::BangEq
                        | TokenKind::Lt
                        | TokenKind::Le
                        | TokenKind::Gt
                        | TokenKind::Ge
                )
            });

            let starts_with_cont = {
                let s = &raw_line[i..];
                s.starts_with('?')
                    || s.starts_with(':')
                    || s.starts_with("and ")
                    || s.starts_with("or ")
                    || s.starts_with("&&")
                    || s.starts_with("||")
                    || s.starts_with('.')
            };

            let is_continuation = prev_continues || (starts_with_cont && indent > cur_indent);

            if !is_continuation {
                // Pine uses multiples of 4 for new blocks; a non-multiple-of-4 indent greater
                // than cur_indent is a line continuation of the previous statement.
                if indent > cur_indent {
                    let diff = indent - cur_indent;
                    let after_block_header = tokens.last().is_some_and(|t| {
                        matches!(t.kind, TokenKind::FatArrow) || prev_line_is_block_opener(&tokens)
                    });
                    if after_block_header || diff % 4 == 0 {
                        if !tokens.is_empty()
                            && !matches!(
                                tokens.last().map(|t| &t.kind),
                                Some(TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent)
                            )
                        {
                            tokens.push(Token {
                                kind: TokenKind::Newline,
                                span: Span::new(line_no, 1),
                            });
                        }
                        indent_stack.push(indent);
                        tokens.push(Token {
                            kind: TokenKind::Indent,
                            span: Span::new(line_no, indent + 1),
                        });
                    }
                    // else: continuation of previous statement (no Newline, no Indent)
                } else {
                    if !tokens.is_empty()
                        && !matches!(
                            tokens.last().map(|t| &t.kind),
                            Some(TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent)
                        )
                    {
                        tokens.push(Token {
                            kind: TokenKind::Newline,
                            span: Span::new(line_no, 1),
                        });
                    }
                    while indent_stack.len() > 1 && *indent_stack.last().unwrap() > indent {
                        indent_stack.pop();
                        tokens.push(Token {
                            kind: TokenKind::Dedent,
                            span: Span::new(line_no, indent + 1),
                        });
                    }
                }
            }
        }

        // Tokenize the line contents.
        let chars: Vec<char> = raw_line[i..].chars().collect();
        let mut c_idx = 0;
        let col_base = indent + 1;
        while c_idx < chars.len() {
            let c = chars[c_idx];
            let col = col_base + c_idx;
            if c == ' ' || c == '\t' || c == '\r' {
                c_idx += 1;
                continue;
            }
            if c == '/' && chars.get(c_idx + 1) == Some(&'/') {
                break;
            }

            // Color literal #RRGGBB or #RRGGBBAA
            if c == '#' {
                let start = c_idx;
                c_idx += 1;
                while c_idx < chars.len() && chars[c_idx].is_ascii_hexdigit() {
                    c_idx += 1;
                }
                let hex: String = chars[start..c_idx].iter().collect();
                if hex.len() != 7 && hex.len() != 9 {
                    return Err(LexError {
                        line: line_no,
                        col,
                        message: format!("invalid colour literal `{hex}`"),
                    });
                }
                tokens.push(Token {
                    kind: TokenKind::Color(hex),
                    span: Span::new(line_no, col),
                });
                continue;
            }

            // String literal
            if c == '"' || c == '\'' {
                let quote = c;
                c_idx += 1;
                let mut s = String::new();
                let mut closed = false;
                while c_idx < chars.len() {
                    let ch = chars[c_idx];
                    if ch == '\\' && c_idx + 1 < chars.len() {
                        c_idx += 1;
                        match chars[c_idx] {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            'r' => s.push('\r'),
                            '\\' => s.push('\\'),
                            '\'' => s.push('\''),
                            '"' => s.push('"'),
                            other => s.push(other),
                        }
                        c_idx += 1;
                    } else if ch == quote {
                        c_idx += 1;
                        closed = true;
                        break;
                    } else {
                        s.push(ch);
                        c_idx += 1;
                    }
                }
                if !closed {
                    return Err(LexError {
                        line: line_no,
                        col,
                        message: "unterminated string literal".into(),
                    });
                }
                tokens.push(Token {
                    kind: TokenKind::Str(s),
                    span: Span::new(line_no, col),
                });
                continue;
            }

            // Number literal
            if c.is_ascii_digit()
                || (c == '.' && chars.get(c_idx + 1).is_some_and(|n| n.is_ascii_digit()))
            {
                let start = c_idx;
                let mut seen_dot = c == '.';
                c_idx += 1;
                while c_idx < chars.len() {
                    let ch = chars[c_idx];
                    if ch.is_ascii_digit() {
                        c_idx += 1;
                    } else if ch == '.' && !seen_dot {
                        seen_dot = true;
                        c_idx += 1;
                    } else if ch == 'e' || ch == 'E' {
                        c_idx += 1;
                        if matches!(chars.get(c_idx), Some('+' | '-')) {
                            c_idx += 1;
                        }
                    } else {
                        break;
                    }
                }
                let txt: String = chars[start..c_idx].iter().collect();
                let val: f64 = txt.parse().map_err(|_| LexError {
                    line: line_no,
                    col,
                    message: format!("invalid number `{txt}`"),
                })?;
                tokens.push(Token {
                    kind: TokenKind::Number(val),
                    span: Span::new(line_no, col),
                });
                continue;
            }

            // Identifier or keyword
            if c.is_ascii_alphabetic() || c == '_' {
                let start = c_idx;
                c_idx += 1;
                while c_idx < chars.len()
                    && (chars[c_idx].is_ascii_alphanumeric() || chars[c_idx] == '_')
                {
                    c_idx += 1;
                }
                let word: String = chars[start..c_idx].iter().collect();
                let kind = match word.as_str() {
                    "if" => TokenKind::If,
                    "else" => TokenKind::Else,
                    "for" => TokenKind::For,
                    "to" => TokenKind::To,
                    "by" => TokenKind::By,
                    "in" => TokenKind::In,
                    "while" => TokenKind::While,
                    "switch" => TokenKind::Switch,
                    "var" => TokenKind::Var,
                    "varip" => TokenKind::VarIp,
                    "and" => TokenKind::And,
                    "or" => TokenKind::Or,
                    "not" => TokenKind::Not,
                    "true" => TokenKind::True,
                    "false" => TokenKind::False,
                    "na" => TokenKind::Na,
                    "break" => TokenKind::Break,
                    "continue" => TokenKind::Continue,
                    "import" => TokenKind::Import,
                    "export" => TokenKind::Export,
                    "type" => TokenKind::Type,
                    "method" => TokenKind::Method,
                    _ => TokenKind::Ident(word),
                };
                tokens.push(Token {
                    kind,
                    span: Span::new(line_no, col),
                });
                continue;
            }

            // Two-char operators
            let next = chars.get(c_idx + 1).copied();
            let two = match (c, next) {
                (':', Some('=')) => Some(TokenKind::ColonEq),
                ('=', Some('=')) => Some(TokenKind::EqEq),
                ('=', Some('>')) => Some(TokenKind::FatArrow),
                ('!', Some('=')) => Some(TokenKind::BangEq),
                ('<', Some('=')) => Some(TokenKind::Le),
                ('>', Some('=')) => Some(TokenKind::Ge),
                ('+', Some('=')) => Some(TokenKind::PlusEq),
                ('-', Some('=')) => Some(TokenKind::MinusEq),
                ('*', Some('=')) => Some(TokenKind::StarEq),
                ('/', Some('=')) => Some(TokenKind::SlashEq),
                ('%', Some('=')) => Some(TokenKind::PercentEq),
                ('&', Some('&')) => Some(TokenKind::And),
                ('|', Some('|')) => Some(TokenKind::Or),
                _ => None,
            };
            if let Some(kind) = two {
                tokens.push(Token {
                    kind,
                    span: Span::new(line_no, col),
                });
                c_idx += 2;
                continue;
            }

            // Single-char operators & punctuation
            let one = match c {
                '+' => TokenKind::Plus,
                '-' => TokenKind::Minus,
                '*' => TokenKind::Star,
                '/' => TokenKind::Slash,
                '%' => TokenKind::Percent,
                '=' => TokenKind::Eq,
                '<' => TokenKind::Lt,
                '>' => TokenKind::Gt,
                '!' => TokenKind::Not,
                '?' => TokenKind::Question,
                ':' => TokenKind::Colon,
                ',' => TokenKind::Comma,
                '.' => TokenKind::Dot,
                '(' => {
                    bracket_depth += 1;
                    TokenKind::LParen
                }
                ')' => {
                    bracket_depth = (bracket_depth - 1).max(0);
                    TokenKind::RParen
                }
                '[' => {
                    bracket_depth += 1;
                    TokenKind::LBracket
                }
                ']' => {
                    bracket_depth = (bracket_depth - 1).max(0);
                    TokenKind::RBracket
                }
                ';' => TokenKind::Newline,
                other => {
                    return Err(LexError {
                        line: line_no,
                        col,
                        message: format!("unexpected character `{other}`"),
                    });
                }
            };
            tokens.push(Token {
                kind: one,
                span: Span::new(line_no, col),
            });
            c_idx += 1;
        }
    }

    if !tokens.is_empty()
        && !matches!(
            tokens.last().map(|t| &t.kind),
            Some(TokenKind::Newline | TokenKind::Dedent)
        )
    {
        tokens.push(Token {
            kind: TokenKind::Newline,
            span: Span::new(lines.len().max(1), 1),
        });
    }
    while indent_stack.len() > 1 {
        indent_stack.pop();
        tokens.push(Token {
            kind: TokenKind::Dedent,
            span: Span::new(lines.len().max(1), 1),
        });
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(lines.len().max(1), 1),
    });

    Ok(LexOutput { version, tokens })
}

/// Returns true if the current logical line (since the last Newline/Indent/Dedent)
/// starts with a block-opening construct (`if`, `else`, `for`, `while`, `switch`)
/// or contains `=>`.
fn prev_line_is_block_opener(tokens: &[Token]) -> bool {
    let mut idx = tokens.len();
    while idx > 0 {
        idx -= 1;
        match tokens[idx].kind {
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent => {
                let first = tokens.get(idx + 1).map(|t| &t.kind);
                return is_block_start_slice(&tokens[idx + 1..], first);
            }
            _ => {}
        }
    }
    let first = tokens.first().map(|t| &t.kind);
    is_block_start_slice(tokens, first)
}

fn is_block_start_slice(line: &[Token], first: Option<&TokenKind>) -> bool {
    if matches!(
        first,
        Some(
            TokenKind::If | TokenKind::Else | TokenKind::For | TokenKind::While | TokenKind::Switch
        )
    ) {
        return true;
    }
    // `x = if ...` or `x = switch ...` or `f(a) =>`
    line.iter().any(|t| {
        matches!(
            t.kind,
            TokenKind::FatArrow | TokenKind::If | TokenKind::Else | TokenKind::Switch
        )
    })
}
