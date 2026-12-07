"""Which order comments does this MetaTrader terminal accept?

Since 18 Sep every managed exit from the auto-strategy harness failed with
order_send -> (-2, 'Invalid "comment" argument'): 36,070 rejected closes, six
successful. The host already strips comments to letters, digits and " _-." and
cuts them to 31 characters, so the rule MT5 is enforcing is something else.

This asks the terminal with order_check, which validates a request and places
nothing. It never calls order_send.

    python -m tools.comment_probe
"""

from __future__ import annotations

import MetaTrader5 as mt5

SANITISED = [
    "HTF trend invalidated",
    "Time stop no follow-through",
    "Give-back reached 1.23R back to",
    "H1 closed back through entry af",
    "Quick exit lower timeframe mome",
    "Mobile close",
    "Clock flatten",
]
# Controls that isolate one property at a time.
CONTROLS = [
    "",
    "a",
    "abcdefghijklmnopqrstuvwxyz",        # 26, letters only
    "abcdefghijklmnopqrstuvwxyzabcd",    # 30
    "abcdefghijklmnopqrstuvwxyzabcde",   # 31
    "with space",
    "with-dash",
    "with.dot",
    "with_underscore",
]


def main() -> int:
    if not mt5.initialize():
        print("could not attach to the terminal:", mt5.last_error())
        return 1
    try:
        tick = mt5.symbol_info_tick("XAUUSD")
        if tick is None:
            print("no XAUUSD tick:", mt5.last_error())
            return 1
        for comment in CONTROLS + SANITISED:
            request = {
                "action": mt5.TRADE_ACTION_DEAL,
                "symbol": "XAUUSD",
                "volume": 0.01,
                "type": mt5.ORDER_TYPE_SELL,
                "price": float(tick.bid),
                "deviation": 20,
                "magic": 0,
                "comment": comment,
                "type_time": mt5.ORDER_TIME_GTC,
                "type_filling": mt5.ORDER_FILLING_IOC,
            }
            result = mt5.order_check(request)
            verdict = "ACCEPTED" if result is not None else f"REJECTED {mt5.last_error()}"
            print(f"{len(comment):>3}  {comment!r:<38} {verdict}")
    finally:
        mt5.shutdown()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
