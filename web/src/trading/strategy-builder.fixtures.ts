// Strategy documents for the builder's round-trip tests, exactly as gd-core writes them.
/** Every field the builder knows about, plus ones it does not. */
export const FULL_STRATEGY = `{"id":"s-full","name":"Gold full","enabled":true,"symbols":["XAUUSD","NAS100"],"timeframe":"M15",` +
  `"entry":{"kind":"structure_break","kinds":["bos","choch"]},"with_bias_only":true,"risk_pct":0.5,"stop":{"mode":"atr","multiple":1.5},` +
  `"tp_r":2,"session":{"start_minute":420,"end_minute":1200,"days":[true,true,true,true,true,false,false]},"max_positions":1,"cooldown_bars":3,` +
  `"daily_loss_stop":0,"evidence":{"folds":4,"oos_sharpe":0.8,"deflated":0.62,"passed":true},"exit_h1_against":null,"silence_posts":{"entries":true},` +
  `"alert":true,"exits":{"breakeven_r":1,"lock_r":0.05,"trail_after_r":1.5,"trail_atr":1,"target_at_level":true,"level_min_r":0.5,"level_buffer_atr":0.1,` +
  `"pyramid":{"step_r":1,"max_adds":2,"require_protected":true,"lot_rule":{"rule":"same"}}},"confirmations":[` +
  `{"kind":"ema_trend","fast":20,"slow":50,"timeframe":"H1"},{"kind":"rsi","period":14,"min":50,"max":80,"mirror":true},` +
  `{"kind":"atr_band","period":14,"min_pips":10,"max_pips":0},{"kind":"htf_bias","timeframe":"H4"},` +
  `{"kind":"near_level","levels":"period_levels","max_atr":0.5},{"kind":"away_from_level","max_atr":1},{"kind":"candle","pattern":"engulfing"}],` +
  `"also":[{"kind":"level_bounce","min_touches":2},{"kind":"trend_line_break","min_score":0.5},{"kind":"research","model":{"setup":"fvg_retest","lookback":20}}],` +
  `"combine":"any","within_bars":3,"future_field":{"kept":[1,2,3]}}`;
export const OLD_STRATEGY = `{"id":"s-old","name":"Old one","enabled":false,"symbols":["XAUUSD"],"timeframe":"H1","entry":{"kind":"level_bounce","min_touches":3},` +
  `"with_bias_only":false,"risk_pct":1,"stop":{"mode":"last_swing","pad_atr":0.25},"tp_r":1.5,"session":{"start_minute":0,"end_minute":0,` +
  `"days":[true,true,true,true,true,false,false]},"max_positions":2,"cooldown_bars":0,"daily_loss_stop":50}`;

