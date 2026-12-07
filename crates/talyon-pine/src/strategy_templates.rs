//! Built-in Pine Script v5/v6 Strategy Templates.
//!
//! Six well-known, transparent strategy playbooks with explicit regime filters,
//! volatility-scaled stops (ATR), non-repainting higher-timeframe context, and
//! clear exits. Ready to inspect, backtest, and customise in the Strategy lab.

use crate::examples::PineExample;

pub fn strategy_templates() -> Vec<PineExample> {
    vec![
        PineExample {
            id: "liquidity_sweep_reclaim",
            name: "Liquidity sweep & reclaim",
            kind: "strategy",
            category: "Structure",
            description: "Waits for price to sweep a recent N-bar high or low and close back inside the range in the direction of the higher-timeframe trend, with an ATR-padded stop.",
            source: r#"//@version=5
strategy("Liquidity sweep & reclaim", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

sweepLen = input.int(20, "Swing lookback", minval=5, maxval=100)
htf      = input.timeframe("60", "Trend timeframe")
htfLen   = input.int(50, "Trend EMA length", minval=10, maxval=200)
atrLen   = input.int(14, "ATR length", minval=5, maxval=50)
slPad    = input.float(0.5, "Stop buffer (ATR)", minval=0.1, maxval=3.0)
rrTarget = input.float(2.5, "Target reward-to-risk", minval=1.0, maxval=8.0)

htfBias = request.security(syminfo.tickerid, htf, ta.ema(close, htfLen))
prevHi  = ta.highest(high, sweepLen)[1]
prevLo  = ta.lowest(low, sweepLen)[1]
atrVal  = ta.atr(atrLen)

// Bullish sweep: wick pierces prior low, candle closes firmly back above it in uptrend
bullSweep = low < prevLo and close > prevLo and close > open and close > htfBias
// Bearish sweep: wick pierces prior high, candle closes firmly back below it in downtrend
bearSweep = high > prevHi and close < prevHi and close < open and close < htfBias

plot(htfBias, "Trend EMA", color=color.yellow, linewidth=2)
plot(prevHi, "Range high", color=color.red)
plot(prevLo, "Range low", color=color.green)

if bullSweep and strategy.position_size == 0
    stopPx = low - atrVal * slPad
    risk   = close - stopPx
    tpPx   = close + risk * rrTarget
    strategy.entry("Sweep Long", strategy.long, comment="Sweep reclaim buy")
    strategy.exit("Long Exit", "Sweep Long", stop=stopPx, limit=tpPx)

if bearSweep and strategy.position_size == 0
    stopPx = high + atrVal * slPad
    risk   = stopPx - close
    tpPx   = close - risk * rrTarget
    strategy.entry("Sweep Short", strategy.short, comment="Sweep reclaim sell")
    strategy.exit("Short Exit", "Sweep Short", stop=stopPx, limit=tpPx)
"#,
        },
        PineExample {
            id: "regime_breakout_trail",
            name: "Regime-filtered breakout",
            kind: "strategy",
            category: "Trend",
            description: "Donchian channel breakout gated by an ADX trend-strength filter and long EMA, using a shorter channel exit to trail sustained moves.",
            source: r#"//@version=5
strategy("Regime-filtered breakout", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

breakLen  = input.int(20, "Entry channel bars", minval=5, maxval=100)
exitLen   = input.int(10, "Trailing exit bars", minval=3, maxval=60)
trendLen  = input.int(100, "Regime EMA", minval=20, maxval=300)
adxLen    = input.int(14, "ADX length", minval=5, maxval=50)
adxMin    = input.float(20.0, "Minimum ADX", minval=10.0, maxval=45.0)
atrMult   = input.float(2.2, "Initial stop (ATR)", minval=0.8, maxval=5.0)

hiEntry = ta.highest(high, breakLen)[1]
loEntry = ta.lowest(low, breakLen)[1]
hiExit  = ta.highest(high, exitLen)[1]
loExit  = ta.lowest(low, exitLen)[1]
regime  = ta.ema(close, trendLen)
atrVal  = ta.atr(14)
[diPlus, diMinus, adxVal] = ta.dmi(adxLen, adxLen)

trending = adxVal >= adxMin

plot(regime, "Regime EMA", color=color.orange, linewidth=2)
plot(hiEntry, "Breakout high", color=color.teal)
plot(loEntry, "Breakout low", color=color.maroon)

if trending and close > regime and close > hiEntry and strategy.position_size <= 0
    strategy.entry("Trend Long", strategy.long, comment="Channel breakout buy")
    strategy.exit("Trend Long SL", "Trend Long", stop=close - atrVal * atrMult)

if trending and close < regime and close < loEntry and strategy.position_size >= 0
    strategy.entry("Trend Short", strategy.short, comment="Channel breakout sell")
    strategy.exit("Trend Short SL", "Trend Short", stop=close + atrVal * atrMult)

if strategy.position_size > 0 and close < loExit
    strategy.close("Trend Long", comment="Channel trail exit")
if strategy.position_size < 0 and close > hiExit
    strategy.close("Trend Short", comment="Channel trail exit")
"#,
        },
        PineExample {
            id: "vwap_band_reversion",
            name: "VWAP band mean reversion",
            kind: "strategy",
            category: "Mean reversion",
            description: "Fades 2-sigma stretches away from VWAP back toward fair value, only when ADX confirms a ranging market.",
            source: r#"//@version=5
strategy("VWAP band mean reversion", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

devLen  = input.int(20, "Deviation window", minval=5, maxval=100)
devMult = input.float(2.0, "Band width (sigma)", minval=1.0, maxval=4.0)
adxMax  = input.float(24.0, "Maximum ADX (range filter)", minval=12.0, maxval=40.0)
slMult  = input.float(1.6, "Hard stop (ATR)", minval=0.5, maxval=5.0)

vw      = ta.vwap(hlc3)
sd      = ta.stdev(close, devLen)
upper   = vw + sd * devMult
lower   = vw - sd * devMult
atrVal  = ta.atr(14)
[dp, dm, adxVal] = ta.dmi(14, 14)

ranging = adxVal <= adxMax

plot(vw, "VWAP", color=color.yellow, linewidth=2)
plot(upper, "VWAP upper band", color=color.red)
plot(lower, "VWAP lower band", color=color.green)

if ranging and close < lower and close > open and strategy.position_size == 0
    strategy.entry("Fade Long", strategy.long, comment="VWAP lower reclaim")
    strategy.exit("Fade Long Exit", "Fade Long", stop=close - atrVal * slMult, limit=vw)

if ranging and close > upper and close < open and strategy.position_size == 0
    strategy.entry("Fade Short", strategy.short, comment="VWAP upper rejection")
    strategy.exit("Fade Short Exit", "Fade Short", stop=close + atrVal * slMult, limit=vw)
"#,
        },
        PineExample {
            id: "volatility_squeeze_breakout",
            name: "Volatility squeeze breakout",
            kind: "strategy",
            category: "Volatility",
            description: "Enters on the first bar releasing from a Bollinger-inside-Keltner compression in the direction of the 50 EMA, with ATR-scaled stop and target.",
            source: r#"//@version=5
strategy("Volatility squeeze breakout", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

len     = input.int(20, "Channel length", minval=8, maxval=100)
bbMult  = input.float(2.0, "Bollinger multiplier", minval=1.0, maxval=4.0)
kcMult  = input.float(1.5, "Keltner multiplier", minval=0.8, maxval=3.5)
slMult  = input.float(1.5, "Stop (ATR)", minval=0.5, maxval=4.0)
tpMult  = input.float(3.0, "Target (ATR)", minval=1.0, maxval=8.0)

[bbMid, bbUp, bbLo] = ta.bb(close, len, bbMult)
[kcMid, kcUp, kcLo] = ta.kc(close, len, kcMult)
ema50  = ta.ema(close, 50)
atrVal = ta.atr(14)

inSqueeze = bbUp < kcUp and bbLo > kcLo
fired     = inSqueeze[1] and not inSqueeze
momUp     = close > bbMid and close > ema50 and close > open
momDown   = close < bbMid and close < ema50 and close < open

plot(ema50, "EMA 50", color=color.orange, linewidth=2)
plot(bbUp, "Bollinger upper", color=color.blue)
plot(bbLo, "Bollinger lower", color=color.blue)
bgcolor(inSqueeze ? color.new(color.yellow, 86) : na)

if fired and momUp and strategy.position_size == 0
    strategy.entry("Squeeze Long", strategy.long, comment="Squeeze release buy")
    strategy.exit("Squeeze Long Exit", "Squeeze Long", stop=close - atrVal * slMult, limit=close + atrVal * tpMult)

if fired and momDown and strategy.position_size == 0
    strategy.entry("Squeeze Short", strategy.short, comment="Squeeze release sell")
    strategy.exit("Squeeze Short Exit", "Squeeze Short", stop=close + atrVal * slMult, limit=close - atrVal * tpMult)
"#,
        },
        PineExample {
            id: "rsi2_trend_pullback",
            name: "RSI(2) trend pullback",
            kind: "strategy",
            category: "Mean reversion",
            description: "Buys sharp 2-period RSI dips inside a 200 EMA uptrend (or sells spikes in a downtrend) and exits when price snaps back across a 5-bar average.",
            source: r#"//@version=5
strategy("RSI(2) trend pullback", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

trendLen = input.int(200, "Trend EMA", minval=50, maxval=400)
fastExit = input.int(5, "Exit SMA", minval=2, maxval=20)
rsiBuy   = input.float(10.0, "RSI(2) buy level", minval=2.0, maxval=25.0)
rsiSell  = input.float(90.0, "RSI(2) sell level", minval=75.0, maxval=98.0)
slMult   = input.float(2.0, "Protective stop (ATR)", minval=0.8, maxval=6.0)

trend  = ta.ema(close, trendLen)
exitMa = ta.sma(close, fastExit)
r2     = ta.rsi(close, 2)
atrVal = ta.atr(14)

plot(trend, "EMA 200", color=color.yellow, linewidth=2)
plot(exitMa, "Exit SMA(5)", color=color.aqua)

if close > trend and r2 < rsiBuy and strategy.position_size == 0
    strategy.entry("RSI2 Long", strategy.long, comment="RSI(2) dip buy")
    strategy.exit("RSI2 Long SL", "RSI2 Long", stop=close - atrVal * slMult)

if strategy.position_size > 0 and close > exitMa
    strategy.close("RSI2 Long", comment="SMA(5) snapback")

if close < trend and r2 > rsiSell and strategy.position_size == 0
    strategy.entry("RSI2 Short", strategy.short, comment="RSI(2) spike sell")
    strategy.exit("RSI2 Short SL", "RSI2 Short", stop=close + atrVal * slMult)

if strategy.position_size < 0 and close < exitMa
    strategy.close("RSI2 Short", comment="SMA(5) snapback")
"#,
        },
        PineExample {
            id: "opening_range_vwap",
            name: "Opening range & VWAP",
            kind: "strategy",
            category: "Session",
            description: "Trades breakouts of the opening range only when aligned with VWAP, placing the stop behind the opposite side of the range or an ATR cap.",
            source: r#"//@version=5
strategy("Opening range & VWAP", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

rangeBars = input.int(6, "Opening range bars", minval=2, maxval=30)
slMult    = input.float(1.4, "Stop cap (ATR)", minval=0.5, maxval=4.0)
rr        = input.float(2.2, "Reward-to-risk", minval=1.0, maxval=6.0)

orHi   = ta.highest(high, rangeBars)[1]
orLo   = ta.lowest(low, rangeBars)[1]
vw     = ta.vwap(hlc3)
atrVal = ta.atr(14)

plot(orHi, "Range high", color=color.green)
plot(orLo, "Range low", color=color.red)
plot(vw, "VWAP", color=color.yellow, linewidth=2)

if ta.crossover(close, orHi) and close > vw and strategy.position_size == 0
    stopPx = math.min(orLo, close - atrVal * slMult)
    risk   = math.max(close - stopPx, atrVal * 0.5)
    strategy.entry("ORB Long", strategy.long, comment="Range breakout buy")
    strategy.exit("ORB Long Exit", "ORB Long", stop=close - risk, limit=close + risk * rr)

if ta.crossunder(close, orLo) and close < vw and strategy.position_size == 0
    stopPx = math.max(orHi, close + atrVal * slMult)
    risk   = math.max(stopPx - close, atrVal * 0.5)
    strategy.entry("ORB Short", strategy.short, comment="Range breakout sell")
    strategy.exit("ORB Short Exit", "ORB Short", stop=close + risk, limit=close - risk * rr)
"#,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_strategy_templates_compile_cleanly() {
        let templates = strategy_templates();
        assert_eq!(templates.len(), 6);
        for tpl in templates {
            crate::check(tpl.source)
                .unwrap_or_else(|e| panic!("template {} failed to compile: {e}", tpl.id));
        }
    }
}
