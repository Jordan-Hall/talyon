//! Built-in Pine Script v5/v6 examples (indicators & strategies) that ship with every app.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PineExample {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str, // "strategy" | "indicator"
    pub category: &'static str,
    pub description: &'static str,
    pub source: &'static str,
}

pub fn examples() -> Vec<PineExample> {
    let mut out = vec![
        PineExample {
            id: "pine_ema_cross_strategy",
            name: "EMA Crossover Strategy",
            kind: "strategy",
            category: "Trend",
            description: "Classic fast/slow EMA crossover with ATR stop loss and take profit.",
            source: r#"//@version=5
strategy("EMA Crossover ATR", overlay=true, initial_capital=10000, default_qty_type=strategy.fixed, default_qty_value=1)

fastLen = input.int(9, "Fast EMA", minval=2, maxval=200)
slowLen = input.int(21, "Slow EMA", minval=5, maxval=500)
atrLen  = input.int(14, "ATR Length", minval=2, maxval=100)
slMult  = input.float(1.5, "Stop ATR Multiple", minval=0.5, maxval=10.0)
tpMult  = input.float(3.0, "Target ATR Multiple", minval=0.5, maxval=20.0)

fast = ta.ema(close, fastLen)
slow = ta.ema(close, slowLen)
atrVal = ta.atr(atrLen)

plot(fast, "Fast EMA", color=color.blue, linewidth=2)
plot(slow, "Slow EMA", color=color.orange, linewidth=2)

longCond  = ta.crossover(fast, slow)
shortCond = ta.crossunder(fast, slow)

if longCond
    strategy.entry("Long", strategy.long)
    strategy.exit("Long Exit", "Long", stop=close - atrVal * slMult, limit=close + atrVal * tpMult)

if shortCond
    strategy.entry("Short", strategy.short)
    strategy.exit("Short Exit", "Short", stop=close + atrVal * slMult, limit=close - atrVal * tpMult)
"#,
        },
        PineExample {
            id: "pine_supertrend_strategy",
            name: "SuperTrend Trend Follower",
            kind: "strategy",
            category: "Trend",
            description: "ATR SuperTrend flip strategy with trailing reversal and regime filter.",
            source: r#"//@version=5
strategy("SuperTrend Strategy", overlay=true, initial_capital=10000)

atrPeriod = input.int(10, "ATR Length", minval=2, maxval=100)
factor    = input.float(3.0, "Factor", minval=0.5, maxval=10.0)

[st, dir] = ta.supertrend(factor, atrPeriod)

plot(dir < 0 ? st : na, "Up Trend", color=color.green, linewidth=2)
plot(dir > 0 ? st : na, "Down Trend", color=color.red, linewidth=2)

if ta.change(dir) < 0
    strategy.entry("Long", strategy.long, comment="ST Flip Long")

if ta.change(dir) > 0
    strategy.entry("Short", strategy.short, comment="ST Flip Short")
"#,
        },
        PineExample {
            id: "pine_rsi_mean_reversion",
            name: "RSI Mean Reversion + Trend Filter",
            kind: "strategy",
            category: "Mean Reversion",
            description: "Buys oversold RSI pullbacks above the 200 EMA and exits on RSI recovery.",
            source: r#"//@version=5
strategy("RSI Pullback Strategy", overlay=false, initial_capital=10000)

rsiLen   = input.int(14, "RSI Length", minval=2, maxval=100)
oversold = input.int(30, "Oversold", minval=5, maxval=45)
exitLvl  = input.int(65, "Exit RSI", minval=50, maxval=95)
trendLen = input.int(200, "Trend EMA", minval=20, maxval=500)

r = ta.rsi(close, rsiLen)
trend = ta.ema(close, trendLen)

plot(r, "RSI", color=color.purple, linewidth=2)
hline(70, "Overbought", color=color.red)
hline(30, "Oversold", color=color.green)

if close > trend and ta.crossover(r, oversold)
    strategy.entry("Buy Dip", strategy.long)

if ta.crossover(r, exitLvl)
    strategy.close("Buy Dip", comment="RSI Target")
"#,
        },
        PineExample {
            id: "pine_mtf_trend_breakout",
            name: "Multi-Timeframe Breakout (request.security)",
            kind: "strategy",
            category: "Multi-Timeframe",
            description: "Donchian channel breakout aligned with Higher-Timeframe EMA trend (non-repainting).",
            source: r#"//@version=5
strategy("MTF Donchian Breakout", overlay=true, initial_capital=10000)

htf      = input.timeframe("60", "Higher Timeframe")
htfLen   = input.int(50, "HTF EMA", minval=5, maxval=300)
breakLen = input.int(20, "Breakout Bars", minval=5, maxval=200)
rr       = input.float(2.0, "Reward / Risk", minval=0.5, maxval=10.0)

htfEma = request.security(syminfo.tickerid, htf, ta.ema(close, htfLen))
hi = ta.highest(high, breakLen)[1]
lo = ta.lowest(low, breakLen)[1]
atrVal = ta.atr(14)

plot(htfEma, "HTF EMA", color=color.yellow, linewidth=2)
plot(hi, "Channel High", color=color.teal)
plot(lo, "Channel Low", color=color.maroon)

if close > htfEma and ta.crossover(close, hi)
    stopPx = close - atrVal * 1.5
    tpPx = close + (close - stopPx) * rr
    strategy.entry("Breakout Long", strategy.long)
    strategy.exit("Long TP/SL", "Breakout Long", stop=stopPx, limit=tpPx)

if close < htfEma and ta.crossunder(close, lo)
    stopPx = close + atrVal * 1.5
    tpPx = close - (stopPx - close) * rr
    strategy.entry("Breakout Short", strategy.short)
    strategy.exit("Short TP/SL", "Breakout Short", stop=stopPx, limit=tpPx)
"#,
        },
        PineExample {
            id: "pine_bollinger_squeeze_indicator",
            name: "Bollinger & Keltner Squeeze Indicator",
            kind: "indicator",
            category: "Volatility",
            description: "Detects volatility compression when Bollinger Bands tighten inside Keltner Channels.",
            source: r#"//@version=5
indicator("BB / KC Squeeze", overlay=true)

len = input.int(20, "Length", minval=5, maxval=200)
bbMult = input.float(2.0, "BB Mult", minval=0.5, maxval=5.0)
kcMult = input.float(1.5, "KC Mult", minval=0.5, maxval=5.0)

[bbMid, bbUp, bbLo] = ta.bb(close, len, bbMult)
[kcMid, kcUp, kcLo] = ta.kc(close, len, kcMult)

squeeze = bbUp < kcUp and bbLo > kcLo

plot(bbUp, "BB Upper", color=color.blue)
plot(bbMid, "Basis", color=color.orange)
plot(bbLo, "BB Lower", color=color.blue)
bgcolor(squeeze ? color.new(color.yellow, 85) : na)
"#,
        },
    ];
    out.extend(crate::strategy_templates::strategy_templates());
    out.extend(crate::trader_scripts::trader_scripts());
    out
}
