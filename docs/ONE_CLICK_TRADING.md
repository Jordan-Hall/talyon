# Native one-click trading

With **One-click ON**, tapping the chart's Buy or Sell price submits one market
order immediately. It does not open the ticket or a confirmation dialog.
With it OFF, the same buttons open the full ticket.

By default, one-click sends **no SL and no TP**. The optional **Attach SL/TP
preset to one-click** switch is a global setting. When enabled, the saved
distances produce side-correct SL/TP prices; TP distance zero means no target.

Configure this under **Engine → Trading defaults**, by tapping the size between
Buy / Sell, or under **Chart tools → Trade → One-click sizing & SL/TP presets**.
Global sizing defaults apply unless a symbol has its own override.
Gold and Bitcoin can have separate settings; **Use global sizing defaults**
removes an override. Saving these preferences does not reconnect, arm an engine
or send a trade.

Sizing choices:

- **Fixed lots:** use the selected volume, floored to the broker's lot step.
- **Risk %:** calculate volume from an equity percentage and reference distance.
- **Cash risk:** calculate volume from a cash amount and reference distance.

Distances can be pips or an absolute price movement (for example, 5 price units).
With the SL preset disabled, risk sizing describes P/L over that reference move;
it does **not** set a stop or limit the eventual loss. The settings explain this
sizing estimate. The full ticket also accepts an exact stop price and inherits
the selected symbol's sizing defaults. Estimates exclude fees, financing and
slippage; broker specifications supply tick value in account currency.

The compact chart dock shows the sizing choice, protection mode and quotes.
Detailed sizing configuration lives in its settings sheet. It disables duplicate taps while a request is in flight,
requires an armed engine/current quote, reports rejection/uncertainty and does
not retry a lost response automatically.

## Engine and bridge contract

The authenticated `/one-click` route accepts market orders only and uses the
same serialized, durable mutation dispatch as other orders. Standard `/mutate`,
strategy and provider paths retain their existing stop validation.

An explicitly unprotected one-click request reserves account equity as a
conservative marker of unknown exposure. It bypasses the percentage-risk
admission cap for that request; equity is not claimed to be its maximum loss.
Existing unprotected positions remain visible to risk accounting for later
automated entries. Broker margin, volume, quote and account-binding checks still
apply. Protected one-click orders retain normal entry-risk admission.

The Rust bridge marks the dedicated manual command as `unprotected_manual`.
The Python bridge accepts this strict boolean, keeps unknown stop-risk as null,
and still uses broker `order_check` before sending the same checked request.

Upgrade the Android app, Rust engine and Python bridge together. An older
engine/bridge will reject the new route or the unprotected request; the app does
not silently switch endpoints, retry or invent a stop. These changes do not
resolve the separate MT5 login/server issue.

Validation for this change is limited to offline compilation and Python syntax
inspection. No trading service was started, no login/reconnect was requested,
and no orders were submitted for verification. Device interaction and actual
broker execution remain unverified.
