import { describe, expect, it } from 'vitest';
import {
  candleAt, closedTrades, defaultTimeframe, knownEvents, placeMarks, replayOver, replayReducer, revealedMarks,
  historyWords, reviewBars, reviewSteps, reviewFromDeals, reviewFromJournal, reviewWindow, signalTimeFor, type Replay, type ReviewDeal,
} from './trade-replay';

const deal = (o: Partial<ReviewDeal>): ReviewDeal => ({
  ticket: 1, position_id: 7, symbol: 'XAUUSD', side: 'buy', entry: 'in', volume: 0.1, price: 2650, profit: 0,
  swap: 0, commission: 0, time: 1_000_000, comment: '', ...o,
});

describe('replay state machine', () => {
  const r0: Replay = { total: 10, start: 4, cursor: 4, playing: false, speed: 1 };

  it('plays one candle per tick and stops on the last', () => {
    let r = replayReducer(r0, { type: 'play' });
    expect(r.playing).toBe(true);
    const seen: number[] = [];
    for (let i = 0; i < 20; i++) { r = replayReducer(r, { type: 'tick' }); seen.push(r.cursor); }
    expect(seen.slice(0, 6)).toEqual([5, 6, 7, 8, 9, 10]);
    expect(r).toMatchObject({ cursor: 10, playing: false });
    expect(replayReducer(r, { type: 'tick' })).toBe(r);
  });

  it('restarts from its start when played at the end, and a paused replay ignores ticks', () => {
    const end = { ...r0, cursor: 10 };
    expect(replayReducer(end, { type: 'play' })).toMatchObject({ cursor: 4, playing: true });
    expect(replayReducer(r0, { type: 'tick' })).toBe(r0);
    expect(replayReducer(replayReducer(r0, { type: 'toggle' }), { type: 'toggle' }).playing).toBe(false);
  });

  it('steps pause, clamp at both ends, and scrub stays in range', () => {
    const playing = { ...r0, playing: true };
    expect(replayReducer(playing, { type: 'stepForward' })).toMatchObject({ cursor: 5, playing: false });
    expect(replayReducer(playing, { type: 'stepBack' })).toMatchObject({ cursor: 3, playing: false });
    expect(replayReducer({ ...r0, cursor: 1 }, { type: 'stepBack' }).cursor).toBe(1);
    expect(replayReducer({ ...r0, cursor: 10 }, { type: 'stepForward' }).cursor).toBe(10);
    expect(replayReducer(r0, { type: 'scrub', to: 99 }).cursor).toBe(10);
    expect(replayReducer(r0, { type: 'scrub', to: -5 }).cursor).toBe(1);
    expect(replayReducer(r0, { type: 'scrub', to: 6.6 }).cursor).toBe(7);
    expect(replayReducer(r0, { type: 'scrub', to: Number.NaN })).toBe(r0);
    expect(replayReducer(r0, { type: 'showAll' })).toMatchObject({ cursor: 10, playing: false });
    expect(replayReducer({ ...r0, cursor: 9 }, { type: 'restart' }).cursor).toBe(4);
  });

  it('only takes the four speeds', () => {
    for (const s of [1, 2, 5, 10]) expect(replayReducer(r0, { type: 'speed', speed: s }).speed).toBe(s);
    expect(replayReducer(r0, { type: 'speed', speed: 3 })).toBe(r0);
  });

  it('opens fully revealed with the start at the replay-from candle', () => {
    const times = [100, 200, 300, 400, 500];
    expect(replayOver(times, 300)).toEqual({ total: 5, start: 2, cursor: 5, playing: false, speed: 1 });
    expect(replayOver(times, 50).start).toBe(1);
    expect(replayOver(times, 9999).start).toBe(5);
    expect(() => replayOver([], 0)).toThrow();
  });
});

describe('placement', () => {
  const times = [600, 660, 720, 780];
  it('puts a time on the candle that contains it, and nothing off either end', () => {
    expect(candleAt(times, 600, 60)).toBe(0);
    expect(candleAt(times, 659, 60)).toBe(0);
    expect(candleAt(times, 700, 60)).toBe(1);
    expect(candleAt(times, 839, 60)).toBe(3);
    expect(candleAt(times, 840, 60)).toBeNull();
    expect(candleAt(times, 599, 60)).toBeNull();
    expect(candleAt([], 600, 60)).toBeNull();
    // A gap (weekend): the time belongs to the last candle before it.
    expect(candleAt([600, 660, 9000], 5000, 60)).toBe(1);
  });

  it('reveals a mark only once its candle has been shown', () => {
    const placed = placeMarks([
      { kind: 'entry', time: 665, price: 1, volume: 1 }, { kind: 'exit', time: 790, price: 2, volume: 1 },
      { kind: 'signal', time: 10, price: null, volume: 0 },
    ], times, 60);
    expect(placed.map((p) => [p.mark.kind, p.index])).toEqual([['entry', 1], ['exit', 3]]);
    expect(revealedMarks(placed, 1)).toEqual([]);
    expect(revealedMarks(placed, 2).map((p) => p.mark.kind)).toEqual(['entry']);
    expect(revealedMarks(placed, 4)).toHaveLength(2);
  });

  it('shows structure only once known', () => {
    const events = [{ known_at: 0 }, { known_at: 3 }, { known_at: 4 }];
    expect(knownEvents(events, 4)).toEqual([{ known_at: 0 }, { known_at: 3 }]);
    expect(knownEvents(events, 0)).toEqual([]);
  });
});

describe('window', () => {
  it('chooses the smallest timeframe that fits the trade', () => {
    expect(defaultTimeframe(0, 120 * 60)).toBe('M1');
    expect(defaultTimeframe(0, 121 * 60)).toBe('M5');
    expect(defaultTimeframe(0, 10 * 3600)).toBe('M5');
    expect(defaultTimeframe(0, 11 * 3600)).toBe('M15');
    expect(defaultTimeframe(0, 40 * 3600)).toBe('H1');
    expect(defaultTimeframe(500, 100)).toBe('M1');
  });

  it('fetches warm-up before entry and a tail after the exit, bounded', () => {
    const w = reviewWindow('M5', 3_000_100, 3_003_100);
    // open bar 3_000_000, close bar 3_003_000: 11 candles
    expect(w).toEqual({ timeframe: 'M5', tfSeconds: 300, before: 3_003_000 + 31 * 300, count: 150 + 11 + 30,
      replayFrom: 3_000_000 - 40 * 300, truncated: false });
    const long = reviewWindow('M1', 0, 3000 * 60);
    expect(long.count).toBe(2000);
    expect(long.truncated).toBe(true);
  });
});

describe('trades', () => {
  it('reads entries, partials, exit and broker stamps from deals', () => {
    const r = reviewFromDeals([
      deal({ ticket: 1, time: 100, price: 2650, volume: 0.2, comment: 'Omegas Pulses 4203' }),
      deal({ ticket: 2, entry: 'out', side: 'sell', time: 200, price: 2655, volume: 0.1, profit: 5 }),
      deal({ ticket: 3, entry: 'out', side: 'sell', time: 300, price: 2660, volume: 0.1, profit: 10, comment: '[tp 2660.00]' }),
    ], 90)!;
    expect(r.marks.map((m) => [m.kind, m.time])).toEqual([['signal', 90], ['entry', 100], ['partial', 200], ['exit', 300]]);
    expect(r).toMatchObject({ isBuy: true, openTime: 100, closeTime: 300, entry: 2650, exit: 2657.5, stop: null, targets: [2660], net: 15 });
    expect(reviewFromDeals([deal({ entry: 'out' })])).toBeNull();
    const stopped = reviewFromDeals([deal({}), deal({ entry: 'out', comment: '[sl 2640.5]', time: 1_000_100 })])!;
    expect(stopped.stop).toBe(2640.5);
  });

  it('groups closed positions and leaves open ones out', () => {
    const trades = closedTrades([
      deal({ position_id: 1, time: 10 }), deal({ position_id: 1, entry: 'out', time: 20 }),
      deal({ position_id: 2, time: 30 }), deal({ position_id: 3, time: 5 }), deal({ position_id: 3, entry: 'out', time: 40 }),
    ]);
    expect(trades.map((t) => t.positionId)).toEqual([3, 1]);
  });

  it('reads a journal entry in seconds', () => {
    const r = reviewFromJournal({ symbol: 'XAUUSD', side: 'sell', opened_ms: 1_000_500, closed_ms: 2_000_900, open_price: 2650,
      close_price: 2640, stop_loss: 2660, take_profit: 2630, profit: 10 })!;
    expect(r).toMatchObject({ isBuy: false, openTime: 1000, closeTime: 2000, stop: 2660, targets: [2630] });
    expect(r.marks.map((m) => m.kind)).toEqual(['entry', 'exit']);
    expect(reviewFromJournal({ symbol: 'X', side: 'buy', opened_ms: 1, closed_ms: null, open_price: null, close_price: null,
      stop_loss: null, take_profit: null, profit: null })).toBeNull();
  });

  it('finds a signal by the message id at the end of the opening comment', () => {
    const history = [
      { message: { channel: 'Omegas Pulses', message_id: 4202, at_ms: 1_000_000 } },
      { message: { channel: 'Omegas Pulses', message_id: 4203, at_ms: 1_789_383_999_000 } },
    ];
    expect(signalTimeFor('Omegas Pulses 4203', history)).toBe(1_789_383_999);
    expect(signalTimeFor('Other Channel 4203', history)).toBeNull();
    expect(signalTimeFor('AUTO h1_breakout_v1', history)).toBeNull();
  });

  it('cleans candles: one per time, sorted, wicks cover the body', () => {
    const out = reviewBars([
      { time: 120, open: 2, high: 2, low: 1, close: 3 }, { time: 60, open: 1, high: 1, low: 1, close: 1 },
      { time: 60, open: 1, high: 2, low: 1, close: 1 }, { time: 180, open: Number.NaN, high: 1, low: 1, close: 1 },
    ]);
    expect(out).toEqual([{ time: 60, open: 1, high: 2, low: 1, close: 1 }, { time: 120, open: 2, high: 3, low: 1, close: 3 }]);
  });
});

describe('journal review from synced deals', () => {
  it('marks each part close and reads the stop stamped on the close', () => {
    const r = reviewFromJournal({ symbol: 'XAUUSD', side: 'buy', opened_ms: 1_000_000, closed_ms: 1_600_000, open_price: 2650,
      close_price: 2640, stop_loss: null, take_profit: null, profit: -5, deals: [
        { time_ms: 1_600_000, volume: 0.05, price: 2640, type: 'out', comment: '[sl 2640.00]' },
        { time_ms: 1_000_000, volume: 0.1, price: 2650, type: 'in', comment: 'Omegas Pulses 4203' },
        { time_ms: 1_300_000, volume: 0.05, price: 2655, type: 'partial', comment: '' },
      ] })!;
    expect(r.marks.map((m) => [m.kind, m.time, m.volume])).toEqual([['entry', 1000, 0.1], ['partial', 1300, 0.05], ['exit', 1600, 0.05]]);
    expect(r.stop).toBe(2640);
  });
});

describe('the parts of a trade', () => {
  const at = (entry: number, exit: number | null, total: number) => reviewSteps(entry, exit, total).map((s) => [s.id, s.cursor]);
  it('has only the parts there are candles for', () => {
    expect(at(10, 20, 40)).toEqual([['before', 10], ['entry', 11], ['exit', 21], ['after', 40]]);
    expect(at(10, 39, 40)).toEqual([['before', 10], ['entry', 11], ['exit', 40]]);
    expect(at(0, null, 5)).toEqual([['before', 1], ['entry', 1], ['after', 5]]);
  });
});

it('sums up a period in words', () => {
  expect(historyWords(0, 0, 7)).toBe('No closed trades in the last week');
  expect(historyWords(1, 1, 30)).toBe('1 closed trade in the last month, 1 won (100%)');
  expect(historyWords(3, 1, 90)).toBe('3 closed trades in the last 90 days, 1 won (33%)');
});
