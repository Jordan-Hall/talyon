# Handover: the adviser from app figures and boxes

For the app agent. Branch `t3/tradelm-adviser` (from release/next dff3971; release/next has moved on, so merge first). Nothing in it calls a language model, sends an order or changes a setting.

## In one paragraph
Figures come from the app or from labelled boxes the trader fills in. Code decides. The answer is a fixed sentence. A typed or spoken question never gets a number read out of it and answered: it opens the boxes. Where code read every figure for certain the boxes start filled in, and nothing is answered until the trader has looked and pressed the button.

## Why no model
With a model reading typed questions the adviser failed its fresh test: 76.8% right, 1.1% harmful, 20% needless questions on 280 messages. (98.8% was measured on development cases, partly on sentences the model had been trained on. Never quote it without this result.) This route was then run on the same 280 cases and 840 others with the figures given as data: all 1,120 right, 0 harmful. That is code checked against separately written code. It shows the sums are right, not that people will fill in the boxes correctly.

## What to call
All through the shared core's one JSON entry point (`EngineNative.edgeAi` on Android, `gd_edge_ai` on Windows and iOS, `call_edge` on Linux, the WASM build on the web). Code: `crates/talyon-core/src/adviser/route.rs`.

| Op | In | Out |
|---|---|---|
| `adviser_boxes` | `kind` | the boxes: `key`, `label`, `unit`, `needed`, `from_app` |
| `adviser_prefill` | `text` | `draft`: a form and its `empty` boxes, or null |
| `adviser_answer` | `form`, `held` | `decision` (`verdict`, `sentence`, `numbers`, `missing`) and `empty` |

A form: `{"kind":"size","currency":"£","n":{"equity":5000,"risk_pct":1,"stop_pips":20,"pip_value":10}}`. "swap" and "partial" also take `side` ("buy" or "sell"), "swap" takes `day`, "partial" takes `parts` (`[{"pct":50,"price":1.31},{"price":1.33}]`, no `pct` for the rest). `held` is the reason not to open a trade now, the same text Ask AI already gets.

**Saved rules** are not a box question. In the engine call `adviser::saved_rules(rules, facts, unknown)` with the facts the ticket already uses (`rulebook_engine.rs`, `rule_refusal`). It is not wired to an API route yet.

## What to show
- `ALLOW`: the sentence. For rules it says the trade keeps to the saved rules, never that it is a good trade.
- `BLOCK`: the sentence, in the app's warning style.
- `MISSING`: mark the boxes named in `empty` and show the sentence ("Fill in distance to the stop first."). Show no number, not even part of one.
- `NOT_CODED`: use Ask AI as today.
- `draft` is null: show the list of kinds with no figures filled in. Do not guess the kind.
- A filled-in draft is marked "Check these" and needs a press. Never answer it by itself.
- Speech: read back the filled boxes, then wait. Keep the sentence word for word.

## Never send a stand-in for a figure the app does not know
Leave it out, and the person is asked. A default looks like a fact and gives a confident wrong answer. Known places:
- Android `CoreSpec` defaults to tick value 1.0, contract 100, step 0.01. Use them only when the spec came from the broker.
- Linux `shared_answer` makes up a risk of 0.5, 0.75 or 1% from the account size. Use the saved risk per trade, or leave the box empty.
- Windows and the web send the margin guard's limit as `risk_pct`. The box means the trader's own saved risk, so leave it empty unless that is known.
- Windows passes `eq ?? 10000.0` to `route_decide`. Do not reuse that value here.
- `rule_facts.rs`: a start of day or week that was never seen (0) reads as "no change", and a peak of 0 as "no fall", so a loss rule passes. Put `DayPnlPct`, `WeekPnlPct` or `DrawdownPct` in `unknown` when its start is 0. `saved_rules` then says it could not check. The order check itself is unchanged.

## Which kinds are ready
"Ready" means the core is. No screen exists and no trader has used it.

| Kind | Core | The app has | The trader fills in |
|---|---|---|---|
| Lot size `size` | **ready** | equity, currency, quote; tick value and lot step when read from the broker | stop distance; risk if not saved |
| Price check `price_check` | **ready** | quote age | oldest age allowed; second feed if any |
| Part-closed result `partial` | **ready** | trade history, where the app keeps the parts | the rest |
| Loss room `room` | **ready for one rule set** | use `GET /propguard/status` (`floor`) where the guard is on | the boxes, only when it is off |
| Saved rules | **ready in the core, needs a route** | saved rules and the ticket's facts | nothing |
| Stop-out distance `stop_out` | ready for one trade alone | balance, contract size | leverage and stop-out level: I found neither in the account data |
| Swap `swap` | **not ready** | the broker's swap, when it was read live | |

Limits to respect:
- `size`: `pip_value` must be in the account's own money, for one lot, for that market. If a ticket is open, prefer `POST /trade/preview`.
- `room`: tested only for an overall limit that trails the highest balance, with a daily limit of today's opening. For any other kind of rule use `/propguard/status`, never these boxes. That guard's pre-trade room leaves out today's profit on purpose. For "how much is left" use equity less `floor`, less what open trades can still lose.
- `stop_out`: wrong with other open trades, or when margin changes with price. Hide it then.
- `swap`: the sum always counts Wednesday three times and has no weekend nights. The app knows the broker's real triple day (`SwapTerms.triple_day`), and crypto often charges every night. Leave it out until the sum takes the triple day.
- `rules` as a typed form exists, but do not offer it: use the saved rules.

## What each app has today
| | Ask AI goes through | Sends now |
|---|---|---|
| Android | `EdgeAiEngine.answerQuestion` | equity, risk, held, trades, currency, day limits, quote age |
| Linux | `local_ai.rs` `shared_answer` | the same; risk is made up from the account size |
| Windows | `LocalEdgeAiService`, `answer_question` | equity, held, trades and the rest of `AiCandles.AddAccount`, quote age; `risk_pct` is the margin guard's limit, not the saved risk per trade |
| Web | `answerQuestionOnDevice` | equity, held, trades, currency, quote age; `risk_pct` is the margin guard's limit here too |
| iOS | the hub, `POST /v1/ai/ask` | question, market, limits typed in. `LocalEdgeAiEngine.swift` already wraps `gd_edge_ai`, so the new ops can be called on the phone |

Read from the code, not from running the apps.

## Suggested order
1. Lot size and saved rules, on Android. 2. Price check and loss room from the guard. 3. The other apps. 4. Part-closed. Leave stop-out and swap out for now.

## Tests to keep green
`cargo test -p talyon-core --lib -- adviser:: edge_ai:: ask:: rulebook::`. On each app add: an empty needed box never gives a number; a draft is never answered without a press; a pound account shows no "$".
