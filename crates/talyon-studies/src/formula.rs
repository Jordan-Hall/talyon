//! Formula / Ratio / Spread chart evaluator & Price Scale transforms.
//!
//! Enables OpenMarket-style multi-symbol ratio, spread, and arithmetic formula charts
//! such as `SPY/GLD`, `BTCUSD-ETHUSD`, `XAUUSD/EURUSD`, or `(US30+NAS100)/2`, plus
//! price-axis scale transformations (`Percent`, `Indexed100`, `Log`, `Inverted`).

use crate::Bar;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum FormulaExpr {
    Number(f64),
    Symbol(String),
    Neg(Box<FormulaExpr>),
    Binary {
        op: BinaryOp,
        lhs: Box<FormulaExpr>,
        rhs: Box<FormulaExpr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
}

impl FormulaExpr {
    /// Collect every unique symbol referenced by this formula, in order of appearance.
    pub fn symbols(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_symbols(&mut out);
        out
    }

    fn collect_symbols(&self, out: &mut Vec<String>) {
        match self {
            FormulaExpr::Number(_) => {}
            FormulaExpr::Symbol(s) => {
                if !out.contains(s) {
                    out.push(s.clone());
                }
            }
            FormulaExpr::Neg(e) => e.collect_symbols(out),
            FormulaExpr::Binary { lhs, rhs, .. } => {
                lhs.collect_symbols(out);
                rhs.collect_symbols(out);
            }
        }
    }

    /// Evaluate the expression for a single scalar mapping of symbol -> price.
    pub fn eval_scalar(&self, values: &BTreeMap<String, f64>) -> Option<f64> {
        match self {
            FormulaExpr::Number(n) => Some(*n),
            FormulaExpr::Symbol(s) => values.get(s).copied(),
            FormulaExpr::Neg(e) => e.eval_scalar(values).map(|v| -v),
            FormulaExpr::Binary { op, lhs, rhs } => {
                let a = lhs.eval_scalar(values)?;
                let b = rhs.eval_scalar(values)?;
                let r = match op {
                    BinaryOp::Add => a + b,
                    BinaryOp::Sub => a - b,
                    BinaryOp::Mul => a * b,
                    BinaryOp::Div => {
                        if b.abs() < 1e-12 {
                            return None;
                        }
                        a / b
                    }
                };
                r.is_finite().then_some(r)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Sym(String),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
}

fn tokenize(input: &str) -> Result<Vec<Tok>, String> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut toks = Vec::new();
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '+' => {
                toks.push(Tok::Plus);
                i += 1;
            }
            '-' => {
                toks.push(Tok::Minus);
                i += 1;
            }
            '*' => {
                toks.push(Tok::Star);
                i += 1;
            }
            '/' => {
                toks.push(Tok::Slash);
                i += 1;
            }
            '(' => {
                toks.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                toks.push(Tok::RParen);
                i += 1;
            }
            '0'..='9' | '.' => {
                let start = i;
                while i < bytes.len()
                    && ((bytes[i] as char).is_ascii_digit() || bytes[i] as char == '.')
                {
                    i += 1;
                }
                let n: f64 = input[start..i]
                    .parse()
                    .map_err(|_| format!("invalid number '{}'", &input[start..i]))?;
                toks.push(Tok::Num(n));
            }
            'A'..='Z' | 'a'..='z' | '_' => {
                let start = i;
                while i < bytes.len() {
                    let ch = bytes[i] as char;
                    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == ':' {
                        i += 1;
                    } else {
                        break;
                    }
                }
                toks.push(Tok::Sym(input[start..i].to_ascii_uppercase()));
            }
            other => return Err(format!("unexpected character '{other}' in formula")),
        }
    }
    Ok(toks)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn parse_expr(&mut self) -> Result<FormulaExpr, String> {
        let mut lhs = self.parse_term()?;
        while let Some(op) = match self.peek() {
            Some(Tok::Plus) => Some(BinaryOp::Add),
            Some(Tok::Minus) => Some(BinaryOp::Sub),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_term()?;
            lhs = FormulaExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_term(&mut self) -> Result<FormulaExpr, String> {
        let mut lhs = self.parse_unary()?;
        while let Some(op) = match self.peek() {
            Some(Tok::Star) => Some(BinaryOp::Mul),
            Some(Tok::Slash) => Some(BinaryOp::Div),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = FormulaExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<FormulaExpr, String> {
        if matches!(self.peek(), Some(Tok::Minus)) {
            self.pos += 1;
            return Ok(FormulaExpr::Neg(Box::new(self.parse_unary()?)));
        }
        if matches!(self.peek(), Some(Tok::Plus)) {
            self.pos += 1;
            return self.parse_unary();
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<FormulaExpr, String> {
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.pos += 1;
                Ok(FormulaExpr::Number(n))
            }
            Some(Tok::Sym(s)) => {
                self.pos += 1;
                Ok(FormulaExpr::Symbol(s))
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let expr = self.parse_expr()?;
                if !matches!(self.peek(), Some(Tok::RParen)) {
                    return Err("missing closing ')'".into());
                }
                self.pos += 1;
                Ok(expr)
            }
            other => Err(format!("unexpected token {other:?}")),
        }
    }
}

/// Parse a formula chart string like `SPY/GLD`, `BTCUSD-ETHUSD`, or `(US30+NAS100)/2`.
pub fn parse_formula(input: &str) -> Result<FormulaExpr, String> {
    let toks = tokenize(input)?;
    if toks.is_empty() {
        return Err("empty formula".into());
    }
    let mut p = Parser { toks, pos: 0 };
    let expr = p.parse_expr()?;
    if p.pos != p.toks.len() {
        return Err(format!("unexpected trailing token {:?}", p.toks[p.pos]));
    }
    Ok(expr)
}

/// Evaluate a formula across timestamp-aligned OHLCV bar series.
/// Only timestamps present in every referenced symbol are emitted.
pub fn eval_formula_bars(
    expr: &FormulaExpr,
    series: &BTreeMap<String, Vec<Bar>>,
) -> Result<Vec<Bar>, String> {
    let syms = expr.symbols();
    if syms.is_empty() {
        return Err("formula references no symbols".into());
    }
    let mut indexed: Vec<(String, BTreeMap<i64, Bar>)> = Vec::with_capacity(syms.len());
    for s in &syms {
        let bars = series
            .get(s)
            .ok_or_else(|| format!("missing bar series for symbol '{s}'"))?;
        let map: BTreeMap<i64, Bar> = bars.iter().map(|b| (b.time, *b)).collect();
        indexed.push((s.clone(), map));
    }

    let mut out = Vec::new();
    for (&ts, _) in &indexed[0].1 {
        if !indexed[1..].iter().all(|(_, m)| m.contains_key(&ts)) {
            continue;
        }
        let mut opens = BTreeMap::new();
        let mut highs = BTreeMap::new();
        let mut lows = BTreeMap::new();
        let mut closes = BTreeMap::new();
        let mut vol = 0.0;
        for (sym, m) in &indexed {
            let b = m[&ts];
            opens.insert(sym.clone(), b.open);
            highs.insert(sym.clone(), b.high);
            lows.insert(sym.clone(), b.low);
            closes.insert(sym.clone(), b.close);
            vol += b.volume;
        }
        let (Some(o), Some(h_raw), Some(l_raw), Some(c)) = (
            expr.eval_scalar(&opens),
            expr.eval_scalar(&highs),
            expr.eval_scalar(&lows),
            expr.eval_scalar(&closes),
        ) else {
            continue;
        };
        let high = o.max(c).max(h_raw).max(l_raw);
        let low = o.min(c).min(h_raw).min(l_raw);
        out.push(Bar {
            time: ts,
            open: o,
            high,
            low,
            close: c,
            volume: vol,
        });
    }
    Ok(out)
}

/// Price-axis scale modes (parity with OpenMarket / institutional terminals).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PriceScaleMode {
    #[default]
    Linear,
    Logarithmic,
    Percent,
    Indexed100,
    Inverted,
}

/// Transform a close/bar series for the selected [`PriceScaleMode`] using the first bar's
/// close (or `anchor`) as baseline.
pub fn transform_price_scale(bars: &[Bar], mode: PriceScaleMode) -> Vec<Bar> {
    let Some(first) = bars.first() else {
        return Vec::new();
    };
    let anchor = if first.close.abs() > 1e-12 {
        first.close
    } else {
        1.0
    };
    let map_px = |p: f64| -> f64 {
        match mode {
            PriceScaleMode::Linear => p,
            PriceScaleMode::Logarithmic => {
                if p > 0.0 {
                    p.ln()
                } else {
                    0.0
                }
            }
            PriceScaleMode::Percent => (p - anchor) / anchor * 100.0,
            PriceScaleMode::Indexed100 => (p / anchor) * 100.0,
            PriceScaleMode::Inverted => -p,
        }
    };
    bars.iter()
        .map(|b| {
            let o = map_px(b.open);
            let h = map_px(b.high);
            let l = map_px(b.low);
            let c = map_px(b.close);
            Bar {
                time: b.time,
                open: o,
                high: h.max(l).max(o).max(c),
                low: h.min(l).min(o).min(c),
                close: c,
                volume: b.volume,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_bar(time: i64, p: f64) -> Bar {
        Bar {
            time,
            open: p,
            high: p + 1.0,
            low: p - 1.0,
            close: p,
            volume: 10.0,
        }
    }

    #[test]
    fn ratio_and_spread_formulas_evaluate_aligned_bars() {
        let mut map = BTreeMap::new();
        map.insert("SPY".into(), vec![mk_bar(100, 500.0), mk_bar(200, 510.0)]);
        map.insert("GLD".into(), vec![mk_bar(100, 250.0), mk_bar(200, 255.0)]);
        let expr = parse_formula("SPY / GLD").unwrap();
        assert_eq!(expr.symbols(), vec!["SPY", "GLD"]);
        let ratio = eval_formula_bars(&expr, &map).unwrap();
        assert_eq!(ratio.len(), 2);
        assert!((ratio[0].close - 2.0).abs() < 1e-9);
        assert!((ratio[1].close - 2.0).abs() < 1e-9);

        let spread = parse_formula("(SPY - 2 * GLD) + 10").unwrap();
        let sb = eval_formula_bars(&spread, &map).unwrap();
        assert!((sb[0].close - 10.0).abs() < 1e-9);
    }

    #[test]
    fn price_scale_modes_transform_correctly() {
        let bars = vec![mk_bar(100, 100.0), mk_bar(200, 110.0)];
        let pct = transform_price_scale(&bars, PriceScaleMode::Percent);
        assert!((pct[0].close - 0.0).abs() < 1e-9);
        assert!((pct[1].close - 10.0).abs() < 1e-9);

        let idx = transform_price_scale(&bars, PriceScaleMode::Indexed100);
        assert!((idx[0].close - 100.0).abs() < 1e-9);
        assert!((idx[1].close - 110.0).abs() < 1e-9);

        let inv = transform_price_scale(&bars, PriceScaleMode::Inverted);
        assert!((inv[1].close - (-110.0)).abs() < 1e-9);
        assert!(inv[1].high >= inv[1].low);
    }
}
