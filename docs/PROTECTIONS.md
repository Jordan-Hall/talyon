# Account protections

The owner's rule (3 Oct 2026): as much as possible is configurable on the phone, and no account protection is on by default. Turn on the ones you want in **Settings → Protections**. The native app has this screen (the React Native app was removed on 12 Nov 2026).

When this change shipped, gd-core moved any setting still at its old default to off. It did this once per install (ledger flag `protection_defaults_2026_10_03`). A value someone had changed was kept.

## Account protections (settings, `gd-core` `Settings`)

| Name | What it does | Default | Where to change it |
|---|---|---|---|
| Risk cap (`account_risk_cap_pct`) | Refuses new trades once the cash at risk on open trades and orders would exceed this share of equity. 0 means no cap. | Off (0). Was 10% | Settings → Protections |
| Max risk per trade (`max_trade_risk_pct`, `max_trade_risk_cash`) | Refuses a trade that would lose more than this share of equity, or this much money, at its stop. Unlike a strategy's or channel's risk, it holds at the broker's smallest lot too. A hand trade with no stop is not covered: add a rule that requires a stop for that. | Off (0) | Settings → Protections |
| Daily loss stop (`signal_daily_loss_pct`) | Stops new signal and strategy entries once the day is down this % from its starting equity. | Off (0). Was 10% | Settings → Protections |
| One direction per symbol (`allow_hedging` = false) | Refuses an entry against an open trade on the same symbol. A signal against one waits for you to close the open trade or skip the signal. | On: hedging refused unless you turn it on (owner's rule, 30 Sep) | Settings → Protections |
| Forbid hedging (`forbid_hedging`) | Never holds a buy and a sell on one symbol. For broker accounts that forbid hedging, such as one with an equity bonus. | Off | Settings → Protections |
| Trim signal layers to budget (`signals_keep_all_layers` = false) | Drops a signal's later layers when all of them at minimum lot would risk more than the signal's budget. | Off: layers kept. Was on | Settings → Protections |
| Signals may exceed the cap at minimum lot (`signals_ignore_risk_cap`) | Lets a signal still place at the broker's smallest lot when it is too big for the risk cap. | On (this allows trades; it does not block them) | Settings → Protections |
| Daily target (`daily_target.enabled`) | Banks the day once it is up by the target %, and trails every open stop to lock the target in. | Off | Settings → Protections (details under Trade management) |
| News blackout (`news_blackout`) | No new entries from a set number of minutes before a high-impact release until a set number after. | Off (15 min before, 10 min after when on) | Settings → Protections |
| Quality gate (`admission.require_walkforward`) | A strategy without out-of-sample walk-forward evidence does not trade on its own. | Off | Settings → Protections |
| Auto-cull (`auto_cull.enabled`) | Takes a channel off Auto when its own record turns losing. | Off | Settings → Protections |
| Risk override (`risk_override`) | Raises the position and risk ceilings. It never lowers them. | Off | Not a protection |

## Always on

| Name | What it does | Default | Where to change it |
|---|---|---|---|
| Stop loss and take profit at the broker | Every trade carries its SL and TP at the broker, so they still apply when the phone is off. | Always | Cannot be changed |
| Real-money arming acknowledgement | A real account trades only after you acknowledge that it is real money. | Always | Cannot be changed |
| Stale-price check (`max_quote_age_ms`) | Refuses an entry when the symbol's last price is older than this. It stays on because a frozen feed would size and stop the order on a wrong price. | 60 s | Settings → Protections, as a stepper from 5 to 300 s with no off switch |
| Stale-account check (`max_stale_ms`) | Refuses an entry when the account snapshot is older than this. | 5 s | Engine settings only, 1 to 60 s |

## Per strategy, per channel and per trade

| Name | What it does | Default | Where to change it |
|---|---|---|---|
| Risk per trade (`strategies[].risk_pct`) | % of equity risked on each local strategy trade. | 1% | Strategies → the strategy (0.5, 1, 2, 5 or custom) |
| Hourly exit (`strategies[].exit_h1_against`) | Once the trade has been +0.25R, an hourly close back through the entry closes it. This is the live desk's `h1_against` exit. | On for BTC, off for gold | Strategies → the strategy |
| Strategy max open trades, cooldown, daily loss stop (`max_positions`, `cooldown_bars`, `daily_loss_stop`) | Part of how each strategy was replayed. | 1, 0, off for the H1 presets | Strategy lab |
| Channel limits (`max_baskets`, `max_layers`, `max_stop_pips`, `max_entry_distance_pct`, `risk_cap_pct`, `lot_rule_max_risk_pct`, `require_stated_stop`, `pending_ttl_minutes`) | Each channel's trading rules, usually the brand's recommended setup. | Per channel | Signals → the channel → Rules |
| Channel trailing allowed (`signal_channels[].trailing_allowed`) | Set by the brand from the hub (`channels.trailing`). When off, nothing trails that channel's trades: not the channel rule, not the general rule, not a per-trade setting. | Allowed | The brand's staff: channel admin (web CRM, app staff screens) |
| Trailing for one trade (`/positions/{ticket}/trailing`) | Turns trailing on or off for one open trade, with its own start (+pips or R), distance and step. It replaces the general and channel trailing for that trade only, survives restarts, and is cleared when the trade closes. | Follows the general setting | The trade's manage panel |
| Low-account override | Lets a deterministic strategy place the broker minimum lot when that lot risks more than its budget. | Off, per account, with acknowledgement | Settings → Risk → Small-account execution |

## Phone preferences

| Name | What it does | Default | Where to change it |
|---|---|---|---|
| Biometric to arm (`requireBiometricToArm`) | Asks for a fingerprint or face before arming, as part of the arming acknowledgement. | On whenever an MT5 account is connected | Cannot be changed |
| Quick-trade protection (`quickTradeProtection`) | Attaches the suggested SL and TP to a quick trade. | On | Settings → Risk |
| Drag auto-confirm (`dragAutoConfirm`) | Sends a dragged SL or TP without asking again. | Off | Chart |
