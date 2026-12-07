#!/bin/bash
# Gold auto-strategy exit variants: candles built from every tick, trades walked on each second's high and low tick.
cd /c/Users/Jordan/gold-desk
run() { name=$1; shift; echo "== $name $(date -u +%H:%M)"; env "$@" PYTHONIOENCODING=utf-8 nice -n 10 python -m src.harness.replay_tick_run --symbol XAUUSD --m1 data/xauusd_m1_from_ticks.csv --ticks data/xauusd_ticks_thin.csv --strategies h1_breakout_v1,session_momentum_v1 --since 2026-07-01 > data/audit/auto-exits/$name.txt 2>&1; tail -8 data/audit/auto-exits/$name.txt; }
run A_live
run B_be025 XAU_BREAKEVEN_TRIGGER_R=0.25
run C_be100 XAU_BREAKEVEN_TRIGGER_R=1.0
run D_trail TRAIL_STRATEGIES=h1_breakout_v1,session_momentum_v1 TRAIL_ATR_MULTIPLE=1.0 TRAIL_ACTIVATE_R=0.5
run E_be025_trail XAU_BREAKEVEN_TRIGGER_R=0.25 TRAIL_STRATEGIES=h1_breakout_v1,session_momentum_v1 TRAIL_ATR_MULTIPLE=1.0 TRAIL_ACTIVATE_R=0.5
echo "== done $(date -u +%H:%M)"
