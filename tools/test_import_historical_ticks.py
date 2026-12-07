"""Tests for the tick archive importer (no network)."""

from __future__ import annotations

import datetime as dt
import io
import json
import sys
from pathlib import Path

import numpy as np
import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import import_historical_ticks as imp

MONDAY = (dt.date(2026, 7, 6) - dt.date(1970, 1, 1)).days


def decode(blob: bytes):
    assert blob[:5] == b"GDTK\x01"
    at = 22

    def varint():
        nonlocal at
        v = shift = 0
        while True:
            b = blob[at]
            at += 1
            v |= (b & 0x7F) << shift
            shift += 7
            if b < 0x80:
                return v

    def signed():
        u = varint()
        return (u >> 1) ^ -(u & 1)

    out, t, b, s = [], 0, 0, 0
    for _ in range(varint()):
        t, b, s = t + signed(), b + signed(), s + signed()
        out.append((t, b, b + s))
    assert at == len(blob)
    return out


def cols(rows):
    return tuple(np.array(c, dtype=np.int64) for c in zip(*rows))


def test_a_day_reads_back():
    rows = [(1764000000000, 265010, 265035), (1764000001250, 265020, 265040), (1764000005000, 264995, 265025)]
    blob = imp.encode_day(*cols(rows), 2)
    assert blob[5] == 2 and blob[6:22] == bytes(16)
    assert decode(blob) == rows
    assert decode(imp.encode_day(*(np.array([], dtype=np.int64),) * 3, 2)) == []


def test_quotes_are_new_york_time_on_the_broker_clock():
    line = b"20260705 180001005,3980.635,3981.385,0\n"
    ms, bid, ask = imp.parse_quotes(io.BytesIO(line + line.replace(b"1005,", b"1006,")), 2)
    assert list(ms) == [(MONDAY - 1) * imp.DAY_MS + 25 * imp.HOUR_MS + 1005]  # the repeat says nothing new
    assert (bid[0], ask[0]) == (398064, 398138)


def test_trades_follow_summer_time_and_keep_their_own_price():
    utc = [int(dt.datetime(2026, m, 6, 12, tzinfo=dt.timezone.utc).timestamp()) for m in (1, 7)]
    raw = "".join(f"1,60000.0,1,1,1,{u * 1_000_000},True,True\n" for u in utc)
    ms, bid, ask = imp.parse_trades(io.BytesIO(raw.encode()), 2)
    assert [int(x % imp.DAY_MS // imp.HOUR_MS) for x in ms] == [14, 15]
    assert list(bid) == list(ask) == [6000000, 6000000]


def test_a_month_on_another_clock_is_refused():
    def week(hour):
        return np.array([(MONDAY - 3) * imp.DAY_MS, MONDAY * imp.DAY_MS + (hour - 17) * imp.HOUR_MS])

    imp.check_clock(week(18), 18)
    with pytest.raises(ValueError):
        imp.check_clock(week(17), 18)


def test_only_whole_days_are_written(tmp_path):
    def full(day):
        return [(day * imp.DAY_MS + k * imp.HOUR_MS, 100 + k, 105 + k) for k in range(24)]

    rows = full(MONDAY)[7:] + full(MONDAY + 1)[:10] + full(MONDAY + 2)
    # Monday and Sunday are the ends of the month, so they wait for the other month.
    out = imp.write_month(tmp_path, 2, 3, False, MONDAY, MONDAY + 6, cols(rows))
    days = sorted(p.name for p in tmp_path.glob("*.ticks"))
    assert days == ["2026-07-08.ticks", "2026-07-11.ticks"]  # Tuesday has a hole; Saturday is empty
    assert decode((tmp_path / days[1]).read_bytes()) == []
    assert out == (2, 3)
    imp.write_month(tmp_path, 2, 3, False, MONDAY - 3, MONDAY, cols(full(MONDAY)[:7]))
    assert len(decode((tmp_path / "2026-07-06.ticks").read_bytes())) == 24


def test_thinning_keeps_the_extremes():
    ms, bid = np.array([0, 10, 20, 30, 40, 150]), np.array([5, 9, 6, 1, 7, 8])
    assert list(imp.thin(ms, bid, bid + 1)[1]) == [5, 9, 1, 7, 8]


def test_us30_comes_from_quotes_and_no_candle_is_ever_used():
    assert "US30" in imp.DUKA and len(imp.ALL) == 22
    assert "klines" not in Path(imp.__file__).read_text()


def quotes(mids, step_ms=1000, start=MONDAY * imp.DAY_MS + 3 * imp.HOUR_MS, spread=10):
    ms = start + np.arange(len(mids), dtype=np.int64) * step_ms
    bid = np.array(mids, dtype=np.int64) - spread // 2
    return ms, bid, bid + spread


def test_a_stray_quote_that_returns_at_once_is_a_spike():
    mids = [1_600_000, 1_600_010, 470_000, 1_600_020, 1_600_000]  # one quote 70% away
    ms, bid, ask = imp.despike(*quotes(mids))
    assert len(ms) == 4 and (bid + ask).min() > 3_000_000
    up = [1_600_000, 1_700_000, 1_700_500, 1_600_100, 1_600_000]  # two quotes 6% up, then back
    assert imp.spikes(*quotes(up)).tolist() == [False, True, True, False, False]


def test_a_move_that_holds_is_kept():
    gap = [1_600_000, 1_600_010, 1_700_000, 1_700_020, 1_700_010]  # a reopen 6% higher that stays
    assert not imp.spikes(*quotes(gap)).any()
    small = [1_600_000, 1_606_000, 1_600_000]  # 0.4%: under the threshold
    assert not imp.spikes(*quotes(small)).any()


def test_a_slow_excursion_is_not_a_spike():
    ms, bid, ask = quotes([1_600_000, 1_700_000, 1_700_000, 1_600_000], step_ms=45_000)
    assert not imp.spikes(ms, bid, ask).any()  # away for 90 s: a real move, kept


def test_a_day_on_another_level_is_refused(tmp_path):
    folder = tmp_path / "GER40"
    folder.mkdir()
    day = MONDAY
    friday = quotes([1_643_000, 1_643_200], start=(day - 3) * imp.DAY_MS + 20 * imp.HOUR_MS)
    imp.save(imp.day_path(folder, day - 3), imp.encode_day(*friday, 1))
    before = imp.close_before(folder, day)
    assert before == 1_643_200
    mids = np.full(30, 44_300)  # another index quoted under the same name
    ms, bid, ask = quotes(mids, step_ms=imp.HOUR_MS // 2, start=day * imp.DAY_MS)
    ok, _ = imp.finish_day(folder, day, (ms, bid, ask), 1, 14, False, before)
    assert not ok and not imp.day_path(folder, day).exists()
    ms, bid, ask = quotes(np.full(30, 1_660_000), step_ms=imp.HOUR_MS // 2, start=day * imp.DAY_MS)
    ok, last = imp.finish_day(folder, day, (ms, bid, ask), 1, 14, False, before)
    assert ok and last == 1_660_000
    (rms, rbid, rask), digits = imp.decode_day(imp.day_path(folder, day).read_bytes())
    assert digits == 1 and rms.tolist() == ms.tolist() and rask.tolist() == ask.tolist()


def test_crypto_trade_prints_are_never_despiked(tmp_path):
    folder = tmp_path / "BTCUSD"
    folder.mkdir()
    mids = np.full(4320, 4_000_000)  # a print every 20 s
    mids[2000] = 3_900_000  # a print 2.5% down that bounces straight back: a real fill on a thin book
    ms, bid, ask = quotes(mids, step_ms=20_000, start=MONDAY * imp.DAY_MS)
    ok, _ = imp.finish_day(folder, MONDAY, (ms, bid, ask), 2, 1, True, None)
    assert ok
    (rms, _, _), _ = imp.decode_day(imp.day_path(folder, MONDAY).read_bytes())
    assert len(rms) == 4320
    ok, _ = imp.finish_day(tmp_path, MONDAY, (ms, bid, ask), 2, 1, False, None)
    assert ok and len(imp.decode_day(imp.day_path(tmp_path, MONDAY).read_bytes())[0][0]) == 4319


def test_a_block_on_another_level_is_refused_day_after_day(tmp_path):
    folder = tmp_path / "GER40"
    folder.mkdir()
    before = 1_643_200
    for day in (MONDAY, MONDAY + 1, MONDAY + 2):
        ms, bid, ask = quotes(np.full(30, 44_300), step_ms=imp.HOUR_MS // 2, start=day * imp.DAY_MS)
        ok, before = imp.finish_day(folder, day, (ms, bid, ask), 1, 14, False, before)
        assert not ok and before == 1_643_200
    assert not list(folder.glob("*.ticks"))


def test_excluded_days_are_never_written_again(tmp_path):
    folder = tmp_path / "GER40"
    folder.mkdir()
    date = dt.date(1970, 1, 1) + dt.timedelta(MONDAY)
    (folder / "import.json").write_text(json.dumps({"excluded": {f"{date}:{date}": "another index"}}))
    ms, bid, ask = quotes(np.full(30, 1_660_000), step_ms=imp.HOUR_MS // 2, start=MONDAY * imp.DAY_MS)
    assert imp.finish_day(folder, MONDAY, (ms, bid, ask), 1, 14, False, 1_660_000) == (False, None)
    ms, bid, ask = quotes(np.full(30, 1_660_000), step_ms=imp.HOUR_MS // 2, start=(MONDAY + 1) * imp.DAY_MS)
    assert imp.finish_day(folder, MONDAY + 1, (ms, bid, ask), 1, 14, False, None)[0]
