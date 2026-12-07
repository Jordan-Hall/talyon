//! Recursive-descent parser for Pine Script v4 / v5 / v6.

use crate::ast::*;
use crate::lexer::{LexOutput, Token, TokenKind};

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

pub fn parse(lex: LexOutput) -> Result<Program, ParseError> {
    let mut p = Parser {
        tokens: lex.tokens,
        pos: 0,
        next_site: 1,
    };
    let stmts = p.parse_stmts(false)?;
    Ok(Program {
        version: lex.version,
        stmts,
    })
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    next_site: usize,
}

const TYPE_KEYWORDS: &[&str] = &[
    "series", "simple", "const", "input", "int", "float", "bool", "string", "color", "line",
    "label", "box", "table", "linefill", "polyline", "chart", "array", "matrix", "map",
];

impl Parser {
    fn cur(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn advance(&mut self) -> Token {
        let t = self.cur().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        t
    }

    fn alloc_site(&mut self) -> usize {
        let id = self.next_site;
        self.next_site += 1;
        id
    }

    fn skip_newlines(&mut self) {
        while matches!(self.cur().kind, TokenKind::Newline) {
            self.advance();
        }
    }

    fn err(&self, msg: impl Into<String>) -> ParseError {
        let s = &self.cur().span;
        ParseError {
            line: s.line,
            col: s.col,
            message: msg.into(),
        }
    }

    fn expect(&mut self, expected: TokenKind, what: &str) -> Result<Token, ParseError> {
        if std::mem::discriminant(&self.cur().kind) == std::mem::discriminant(&expected) {
            Ok(self.advance())
        } else {
            Err(self.err(format!("expected {what}, found {:?}", self.cur().kind)))
        }
    }

    fn parse_stmts(&mut self, in_block: bool) -> Result<Vec<Stmt>, ParseError> {
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !matches!(self.cur().kind, TokenKind::Eof) {
            if in_block && matches!(self.cur().kind, TokenKind::Dedent) {
                self.advance();
                break;
            }
            if matches!(self.cur().kind, TokenKind::Dedent) {
                self.advance();
                continue;
            }
            // Skip unsupported top-level import/export/type stubs gracefully
            if matches!(self.cur().kind, TokenKind::Import | TokenKind::Export) {
                self.skip_line();
                self.skip_newlines();
                continue;
            }
            stmts.push(self.parse_stmt()?);
            self.skip_newlines();
        }
        Ok(stmts)
    }

    fn skip_line(&mut self) {
        while !matches!(
            self.cur().kind,
            TokenKind::Newline | TokenKind::Eof | TokenKind::Dedent
        ) {
            self.advance();
        }
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, ParseError> {
        self.skip_newlines();
        if matches!(self.cur().kind, TokenKind::Indent) {
            self.advance();
            self.parse_stmts(true)
        } else {
            // Single-line body on the same line
            let s = self.parse_stmt()?;
            Ok(vec![s])
        }
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        match &self.cur().kind {
            TokenKind::Break => {
                self.advance();
                return Ok(Stmt {
                    span,
                    kind: StmtKind::Break,
                });
            }
            TokenKind::Continue => {
                self.advance();
                return Ok(Stmt {
                    span,
                    kind: StmtKind::Continue,
                });
            }
            TokenKind::If => return self.parse_if_stmt(),
            TokenKind::For => return self.parse_for_stmt(),
            TokenKind::While => return self.parse_while_stmt(),
            TokenKind::Switch => return self.parse_switch_stmt(),
            TokenKind::Var | TokenKind::VarIp => return self.parse_var_decl(),
            TokenKind::LBracket => {
                // Tuple destructuring: `[a, b, c] = expr`
                if self.looks_like_tuple_decl() {
                    return self.parse_tuple_decl(DeclKind::Normal);
                }
            }
            _ => {}
        }

        // Check for typed variable declaration: `float x = ...`, `series float x = ...`, `array<float> a = ...`
        if self.looks_like_typed_decl() {
            return self.parse_typed_decl(DeclKind::Normal);
        }

        // Check for user-defined function: `ident(params) => ...`
        if self.looks_like_fn_decl() {
            return self.parse_fn_decl();
        }

        // Check for simple declaration `ident = expr` or reassignment `ident := expr` / `+=` etc.
        if let TokenKind::Ident(name) = self.cur().kind.clone() {
            match self.peek(1).kind {
                TokenKind::Eq => {
                    self.advance();
                    self.advance();
                    let value = self.parse_expr()?;
                    return Ok(Stmt {
                        span,
                        kind: StmtKind::VarDecl {
                            decl: DeclKind::Normal,
                            name,
                            value,
                        },
                    });
                }
                TokenKind::ColonEq
                | TokenKind::PlusEq
                | TokenKind::MinusEq
                | TokenKind::StarEq
                | TokenKind::SlashEq
                | TokenKind::PercentEq => {
                    self.advance();
                    let op = match self.advance().kind {
                        TokenKind::ColonEq => AssignOp::Assign,
                        TokenKind::PlusEq => AssignOp::AddAssign,
                        TokenKind::MinusEq => AssignOp::SubAssign,
                        TokenKind::StarEq => AssignOp::MulAssign,
                        TokenKind::SlashEq => AssignOp::DivAssign,
                        TokenKind::PercentEq => AssignOp::ModAssign,
                        _ => unreachable!(),
                    };
                    let value = self.parse_expr()?;
                    return Ok(Stmt {
                        span,
                        kind: StmtKind::Reassign { name, op, value },
                    });
                }
                _ => {}
            }
        }

        let expr = self.parse_expr()?;
        Ok(Stmt {
            span,
            kind: StmtKind::Expr(expr),
        })
    }

    fn parse_var_decl(&mut self) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        let decl = match self.advance().kind {
            TokenKind::Var => DeclKind::Var,
            TokenKind::VarIp => DeclKind::VarIp,
            _ => unreachable!(),
        };
        if matches!(self.cur().kind, TokenKind::LBracket) {
            return self.parse_tuple_decl(decl);
        }
        self.skip_type_prefix();
        let name = match self.advance().kind {
            TokenKind::Ident(n) => n,
            other => {
                return Err(ParseError {
                    line: span.line,
                    col: span.col,
                    message: format!("expected variable name after var, found {other:?}"),
                });
            }
        };
        self.expect(TokenKind::Eq, "`=`")?;
        let value = self.parse_expr()?;
        Ok(Stmt {
            span,
            kind: StmtKind::VarDecl { decl, name, value },
        })
    }

    fn looks_like_typed_decl(&self) -> bool {
        let mut idx = self.pos;
        let mut consumed_type = false;
        while let Some(tok) = self.tokens.get(idx) {
            if let TokenKind::Ident(w) = &tok.kind {
                if TYPE_KEYWORDS.contains(&w.as_str()) {
                    consumed_type = true;
                    idx += 1;
                    // Optional generic `<...>` e.g. `array<float>`
                    if matches!(self.tokens.get(idx).map(|t| &t.kind), Some(TokenKind::Lt)) {
                        let mut depth = 1;
                        idx += 1;
                        while idx < self.tokens.len() && depth > 0 {
                            match self.tokens[idx].kind {
                                TokenKind::Lt => depth += 1,
                                TokenKind::Gt => depth -= 1,
                                _ => {}
                            }
                            idx += 1;
                        }
                    }
                    continue;
                }
            }
            break;
        }
        if !consumed_type {
            return false;
        }
        matches!(
            self.tokens.get(idx).map(|t| &t.kind),
            Some(TokenKind::Ident(_))
        ) && matches!(
            self.tokens.get(idx + 1).map(|t| &t.kind),
            Some(TokenKind::Eq)
        )
    }

    fn skip_type_prefix(&mut self) {
        while let TokenKind::Ident(w) = &self.cur().kind {
            if TYPE_KEYWORDS.contains(&w.as_str()) {
                // Only treat as a type prefix if another identifier (the variable name) follows
                let mut look = self.pos + 1;
                if matches!(self.tokens.get(look).map(|t| &t.kind), Some(TokenKind::Lt)) {
                    let mut depth = 1;
                    look += 1;
                    while look < self.tokens.len() && depth > 0 {
                        match self.tokens[look].kind {
                            TokenKind::Lt => depth += 1,
                            TokenKind::Gt => depth -= 1,
                            _ => {}
                        }
                        look += 1;
                    }
                }
                if matches!(
                    self.tokens.get(look).map(|t| &t.kind),
                    Some(TokenKind::Ident(_))
                ) {
                    self.pos = look;
                    continue;
                }
            }
            break;
        }
    }

    fn parse_typed_decl(&mut self, decl: DeclKind) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        self.skip_type_prefix();
        let name = match self.advance().kind {
            TokenKind::Ident(n) => n,
            other => {
                return Err(ParseError {
                    line: span.line,
                    col: span.col,
                    message: format!("expected variable name, found {other:?}"),
                });
            }
        };
        self.expect(TokenKind::Eq, "`=`")?;
        let value = self.parse_expr()?;
        Ok(Stmt {
            span,
            kind: StmtKind::VarDecl { decl, name, value },
        })
    }

    fn looks_like_tuple_decl(&self) -> bool {
        let mut idx = self.pos;
        if !matches!(
            self.tokens.get(idx).map(|t| &t.kind),
            Some(TokenKind::LBracket)
        ) {
            return false;
        }
        idx += 1;
        while idx < self.tokens.len() {
            match &self.tokens[idx].kind {
                TokenKind::RBracket => {
                    return matches!(
                        self.tokens.get(idx + 1).map(|t| &t.kind),
                        Some(TokenKind::Eq)
                    );
                }
                TokenKind::Ident(_) | TokenKind::Comma => idx += 1,
                _ => return false,
            }
        }
        false
    }

    fn parse_tuple_decl(&mut self, decl: DeclKind) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        self.expect(TokenKind::LBracket, "`[`")?;
        let mut names = Vec::new();
        while !matches!(self.cur().kind, TokenKind::RBracket | TokenKind::Eof) {
            match self.advance().kind {
                TokenKind::Ident(n) => names.push(n),
                other => {
                    return Err(ParseError {
                        line: span.line,
                        col: span.col,
                        message: format!(
                            "expected identifier in tuple destructuring, found {other:?}"
                        ),
                    });
                }
            }
            if matches!(self.cur().kind, TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::RBracket, "`]`")?;
        self.expect(TokenKind::Eq, "`=`")?;
        let value = self.parse_expr()?;
        Ok(Stmt {
            span,
            kind: StmtKind::TupleDecl { decl, names, value },
        })
    }

    fn looks_like_fn_decl(&self) -> bool {
        let mut idx = self.pos;
        if !matches!(
            self.tokens.get(idx).map(|t| &t.kind),
            Some(TokenKind::Ident(_))
        ) {
            return false;
        }
        idx += 1;
        if !matches!(
            self.tokens.get(idx).map(|t| &t.kind),
            Some(TokenKind::LParen)
        ) {
            return false;
        }
        let mut depth = 0i32;
        while idx < self.tokens.len() {
            match self.tokens[idx].kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(
                            self.tokens.get(idx + 1).map(|t| &t.kind),
                            Some(TokenKind::FatArrow)
                        );
                    }
                }
                TokenKind::Newline | TokenKind::Eof => return false,
                _ => {}
            }
            idx += 1;
        }
        false
    }

    fn parse_fn_decl(&mut self) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        let name = match self.advance().kind {
            TokenKind::Ident(n) => n,
            _ => unreachable!(),
        };
        self.expect(TokenKind::LParen, "`(`")?;
        let mut params = Vec::new();
        while !matches!(self.cur().kind, TokenKind::RParen | TokenKind::Eof) {
            self.skip_type_prefix();
            let pname = match self.advance().kind {
                TokenKind::Ident(n) => n,
                other => {
                    return Err(ParseError {
                        line: span.line,
                        col: span.col,
                        message: format!("expected parameter name, found {other:?}"),
                    });
                }
            };
            let default = if matches!(self.cur().kind, TokenKind::Eq) {
                self.advance();
                Some(self.parse_expr()?)
            } else {
                None
            };
            params.push(Param {
                name: pname,
                default,
            });
            if matches!(self.cur().kind, TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::RParen, "`)`")?;
        self.expect(TokenKind::FatArrow, "`=>`")?;
        let body = self.parse_block()?;
        Ok(Stmt {
            span,
            kind: StmtKind::FnDecl { name, params, body },
        })
    }

    fn parse_if_stmt(&mut self) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        let (cond, then_body, elif_branches, else_body) = self.parse_if_parts()?;
        Ok(Stmt {
            span,
            kind: StmtKind::If {
                cond,
                then_body,
                elif_branches,
                else_body,
            },
        })
    }

    fn parse_if_parts(
        &mut self,
    ) -> Result<(Expr, Vec<Stmt>, Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>), ParseError> {
        self.expect(TokenKind::If, "`if`")?;
        let cond = self.parse_expr()?;
        let then_body = self.parse_block()?;
        let mut elif_branches = Vec::new();
        let mut else_body = None;
        loop {
            let save = self.pos;
            self.skip_newlines();
            if matches!(self.cur().kind, TokenKind::Else) {
                self.advance();
                if matches!(self.cur().kind, TokenKind::If) {
                    self.advance();
                    let ec = self.parse_expr()?;
                    let eb = self.parse_block()?;
                    elif_branches.push((ec, eb));
                } else {
                    else_body = Some(self.parse_block()?);
                    break;
                }
            } else {
                self.pos = save;
                break;
            }
        }
        Ok((cond, then_body, elif_branches, else_body))
    }

    fn parse_for_stmt(&mut self) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        self.expect(TokenKind::For, "`for`")?;
        let var = match self.advance().kind {
            TokenKind::Ident(n) => n,
            other => {
                return Err(ParseError {
                    line: span.line,
                    col: span.col,
                    message: format!("expected loop variable, found {other:?}"),
                });
            }
        };
        if matches!(self.cur().kind, TokenKind::In) {
            self.advance();
            let iter = self.parse_expr()?;
            let body = self.parse_block()?;
            return Ok(Stmt {
                span,
                kind: StmtKind::ForIn { var, iter, body },
            });
        }
        self.expect(TokenKind::Eq, "`=`")?;
        let start = self.parse_expr()?;
        self.expect(TokenKind::To, "`to`")?;
        let end = self.parse_expr()?;
        let step = if matches!(self.cur().kind, TokenKind::By) {
            self.advance();
            Some(self.parse_expr()?)
        } else {
            None
        };
        let body = self.parse_block()?;
        Ok(Stmt {
            span,
            kind: StmtKind::For {
                var,
                start,
                end,
                step,
                body,
            },
        })
    }

    fn parse_while_stmt(&mut self) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        self.expect(TokenKind::While, "`while`")?;
        let cond = self.parse_expr()?;
        let body = self.parse_block()?;
        Ok(Stmt {
            span,
            kind: StmtKind::While { cond, body },
        })
    }

    fn parse_switch_stmt(&mut self) -> Result<Stmt, ParseError> {
        let span = self.cur().span.clone();
        let (expr, cases) = self.parse_switch_parts()?;
        Ok(Stmt {
            span,
            kind: StmtKind::Switch { expr, cases },
        })
    }

    fn parse_switch_parts(
        &mut self,
    ) -> Result<(Option<Expr>, Vec<(Option<Expr>, Vec<Stmt>)>), ParseError> {
        self.expect(TokenKind::Switch, "`switch`")?;
        let expr = if !matches!(
            self.cur().kind,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Eof
        ) {
            Some(self.parse_expr()?)
        } else {
            None
        };
        self.skip_newlines();
        let mut cases = Vec::new();
        if matches!(self.cur().kind, TokenKind::Indent) {
            self.advance();
            self.skip_newlines();
            while !matches!(self.cur().kind, TokenKind::Dedent | TokenKind::Eof) {
                if matches!(self.cur().kind, TokenKind::FatArrow) {
                    self.advance();
                    let body = self.parse_block()?;
                    cases.push((None, body));
                } else {
                    let cond = self.parse_expr()?;
                    self.expect(TokenKind::FatArrow, "`=>` in switch case")?;
                    let body = self.parse_block()?;
                    cases.push((Some(cond), body));
                }
                self.skip_newlines();
            }
            if matches!(self.cur().kind, TokenKind::Dedent) {
                self.advance();
            }
        }
        Ok((expr, cases))
    }

    // ---- Expressions ----

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        let span = self.cur().span.clone();
        if matches!(self.cur().kind, TokenKind::If) {
            let (cond, then_body, elif_branches, else_body) = self.parse_if_parts()?;
            return Ok(Expr {
                span,
                kind: ExprKind::IfExpr {
                    cond: Box::new(cond),
                    then_body,
                    elif_branches,
                    else_body,
                },
            });
        }
        if matches!(self.cur().kind, TokenKind::Switch) {
            let (expr, cases) = self.parse_switch_parts()?;
            return Ok(Expr {
                span,
                kind: ExprKind::SwitchExpr {
                    expr: expr.map(Box::new),
                    cases,
                },
            });
        }
        self.parse_ternary()
    }

    fn parse_ternary(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_or()?;
        if matches!(self.cur().kind, TokenKind::Question) {
            let span = expr.span.clone();
            self.advance();
            let then_expr = self.parse_expr()?;
            self.expect(TokenKind::Colon, "`:` in ternary expression")?;
            let else_expr = self.parse_expr()?;
            expr = Expr {
                span,
                kind: ExprKind::Ternary {
                    cond: Box::new(expr),
                    then_expr: Box::new(then_expr),
                    else_expr: Box::new(else_expr),
                },
            };
        }
        Ok(expr)
    }

    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_and()?;
        while matches!(self.cur().kind, TokenKind::Or) {
            let span = self.cur().span.clone();
            self.advance();
            let right = self.parse_and()?;
            left = Expr {
                span,
                kind: ExprKind::Binary {
                    op: BinaryOp::Or,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_equality()?;
        while matches!(self.cur().kind, TokenKind::And) {
            let span = self.cur().span.clone();
            self.advance();
            let right = self.parse_equality()?;
            left = Expr {
                span,
                kind: ExprKind::Binary {
                    op: BinaryOp::And,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_comparison()?;
        while matches!(self.cur().kind, TokenKind::EqEq | TokenKind::BangEq) {
            let span = self.cur().span.clone();
            let op = match self.advance().kind {
                TokenKind::EqEq => BinaryOp::Eq,
                TokenKind::BangEq => BinaryOp::Ne,
                _ => unreachable!(),
            };
            let right = self.parse_comparison()?;
            left = Expr {
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_term()?;
        while matches!(
            self.cur().kind,
            TokenKind::Lt | TokenKind::Le | TokenKind::Gt | TokenKind::Ge
        ) {
            let span = self.cur().span.clone();
            let op = match self.advance().kind {
                TokenKind::Lt => BinaryOp::Lt,
                TokenKind::Le => BinaryOp::Le,
                TokenKind::Gt => BinaryOp::Gt,
                TokenKind::Ge => BinaryOp::Ge,
                _ => unreachable!(),
            };
            let right = self.parse_term()?;
            left = Expr {
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_factor()?;
        while matches!(self.cur().kind, TokenKind::Plus | TokenKind::Minus) {
            let span = self.cur().span.clone();
            let op = match self.advance().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => unreachable!(),
            };
            let right = self.parse_factor()?;
            left = Expr {
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn parse_factor(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_unary()?;
        while matches!(
            self.cur().kind,
            TokenKind::Star | TokenKind::Slash | TokenKind::Percent
        ) {
            let span = self.cur().span.clone();
            let op = match self.advance().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Mod,
                _ => unreachable!(),
            };
            let right = self.parse_unary()?;
            left = Expr {
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        let span = self.cur().span.clone();
        match self.cur().kind {
            TokenKind::Minus => {
                self.advance();
                let expr = self.parse_unary()?;
                Ok(Expr {
                    span,
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        expr: Box::new(expr),
                    },
                })
            }
            TokenKind::Plus => {
                self.advance();
                let expr = self.parse_unary()?;
                Ok(Expr {
                    span,
                    kind: ExprKind::Unary {
                        op: UnaryOp::Pos,
                        expr: Box::new(expr),
                    },
                })
            }
            TokenKind::Not => {
                self.advance();
                let expr = self.parse_unary()?;
                Ok(Expr {
                    span,
                    kind: ExprKind::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(expr),
                    },
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.cur().kind {
                TokenKind::Dot => {
                    let span = self.cur().span.clone();
                    self.advance();
                    let field = match self.advance().kind {
                        TokenKind::Ident(f) => f,
                        TokenKind::In => "in".into(),
                        TokenKind::To => "to".into(),
                        TokenKind::By => "by".into(),
                        TokenKind::Type => "type".into(),
                        TokenKind::True => "true".into(),
                        TokenKind::False => "false".into(),
                        other => {
                            return Err(ParseError {
                                line: span.line,
                                col: span.col,
                                message: format!("expected field name after `.`, found {other:?}"),
                            });
                        }
                    };
                    expr = Expr {
                        span,
                        kind: ExprKind::Member {
                            object: Box::new(expr),
                            field,
                        },
                    };
                }
                TokenKind::LBracket => {
                    let span = self.cur().span.clone();
                    self.advance();
                    let index = self.parse_expr()?;
                    self.expect(TokenKind::RBracket, "`]`")?;
                    expr = Expr {
                        span,
                        kind: ExprKind::Index {
                            target: Box::new(expr),
                            index: Box::new(index),
                        },
                    };
                }
                TokenKind::LParen => {
                    let span = self.cur().span.clone();
                    self.advance();
                    let mut args = Vec::new();
                    while !matches!(self.cur().kind, TokenKind::RParen | TokenKind::Eof) {
                        // Named argument `key = value`
                        let arg_name = if let TokenKind::Ident(k) = &self.cur().kind {
                            if matches!(self.peek(1).kind, TokenKind::Eq) {
                                let name = k.clone();
                                self.advance();
                                self.advance();
                                Some(name)
                            } else {
                                None
                            }
                        } else if matches!(self.cur().kind, TokenKind::Type)
                            && matches!(self.peek(1).kind, TokenKind::Eq)
                        {
                            self.advance();
                            self.advance();
                            Some("type".into())
                        } else {
                            None
                        };
                        let value = self.parse_expr()?;
                        args.push(CallArg {
                            name: arg_name,
                            value,
                        });
                        if matches!(self.cur().kind, TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, "`)`")?;
                    let site_id = self.alloc_site();
                    expr = Expr {
                        span,
                        kind: ExprKind::Call {
                            callee: Box::new(expr),
                            args,
                            site_id,
                        },
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.cur().clone();
        let span = tok.span.clone();
        match tok.kind {
            TokenKind::Number(n) => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Number(n),
                })
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Bool(true),
                })
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Bool(false),
                })
            }
            TokenKind::Str(s) => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Str(s),
                })
            }
            TokenKind::Color(c) => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Color(c),
                })
            }
            TokenKind::Na => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Na,
                })
            }
            TokenKind::Ident(name) => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Ident(name),
                })
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "`)`")?;
                Ok(inner)
            }
            TokenKind::LBracket => {
                self.advance();
                let mut items = Vec::new();
                while !matches!(self.cur().kind, TokenKind::RBracket | TokenKind::Eof) {
                    items.push(self.parse_expr()?);
                    if matches!(self.cur().kind, TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RBracket, "`]`")?;
                Ok(Expr {
                    span,
                    kind: ExprKind::Tuple(items),
                })
            }
            other => Err(ParseError {
                line: span.line,
                col: span.col,
                message: format!("unexpected token {other:?}"),
            }),
        }
    }
}
