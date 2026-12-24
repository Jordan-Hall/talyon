// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { evaluateExecutionPolicy, evaluateReceiptStart, loadExecutionPolicy } from './policy';

const spec = {
  symbol: 'XAUUSD', digits: 2, point: 0.01, tick_size: 0.01, tick_value: 1,
  volume_min: 0.01, volume_step: 0.01, volume_max: 100, contract_size: 100,
  stops_level_points: 0, freeze_level_points: 0,
};
function entry(command: Record<string, unknown>): string {
  return JSON.stringify({ operation: 'protected_entry_risk', command, snapshot: {
    login: 0, server: 'Synthetic', currency: 'USD', balance: 100, equity: 100,
    margin: 0, margin_free: 100, margin_level: 0, positions: [], orders: [],
    specs: { XAUUSD: spec }, quotes: { XAUUSD: { symbol: 'XAUUSD', bid: 2000, ask: 2000.2, time_ms: 0 } }, timestamp_ms: 0,
  } }).replace('"login":0', '"login":9223372036854775807');
}

beforeAll(async () => {
  const bytes = await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm', import.meta.url));
  await loadExecutionPolicy(Uint8Array.from(bytes));
});

describe('actual shared Rust policy WASM', () => {
  it('calculates ask-side market risk locally and refuses unprotected entries', async () => {
    const fetch = vi.spyOn(globalThis, 'fetch');
    try {
      const command = { type: 'market', symbol: 'XAUUSD', side: 'buy', volume: 0.01, sl: 1990, tp: 0 };
      const result = await evaluateExecutionPolicy(entry(command));
      expect(result.ok).toBe(true);
      if (!result.ok || result.result.kind !== 'protected_entry_risk') throw new Error('Missing entry calculation');
      expect(result.result.risk_cash).toBeCloseTo(10.2, 12);
      expect(await evaluateExecutionPolicy(entry({ ...command, sl: 0 }))).toEqual({ ok: false, error: 'protective_stop_required_on_correct_side' });
      expect(await evaluateExecutionPolicy(entry({ type: 'cancel_order', ticket: 1 }))).toEqual({ ok: false, error: 'entry_command_required' });
      expect(fetch).not.toHaveBeenCalled();
    } finally { fetch.mockRestore(); }
  });

  it('preserves all six pending types and conservative stop-limit risk', async () => {
    for (const kind of ['buy_limit', 'sell_limit', 'buy_stop', 'sell_stop', 'buy_stop_limit', 'sell_stop_limit']) {
      const buy = kind.startsWith('buy');
      const result = await evaluateExecutionPolicy(entry({ type: 'pending', symbol: 'XAUUSD', kind,
        volume: 0.01, price: buy ? 2005 : 1995, sl: buy ? 1990 : 2010, tp: buy ? 2020 : 1980,
        stop_limit: kind.endsWith('stop_limit') ? 2000 : 0, expiry: 0,
      }));
      expect(result).toEqual({ ok: true, result: { kind: 'protected_entry_risk', risk_cash: 15 } });
    }
  });

  it('refuses minimum-lot promotion and preserves an indivisible partial close', async () => {
    expect(await evaluateExecutionPolicy(JSON.stringify({ operation: 'size_for_budget', spec, budget: 0.5, per_lot: 1000, allow_minimum: false })))
      .toEqual({ ok: false, error: 'minimum_lot_exceeds_budget' });
    expect(await evaluateExecutionPolicy(JSON.stringify({ operation: 'partial_close_volume', spec, volume: 0.01, fraction: 0.5 })))
      .toEqual({ ok: true, result: { kind: 'partial_close_volume', volume: null } });
  });

  it('enforces positive broker minimums even below the former absolute tolerance', async () => {
    const small = { ...spec, volume_min: 1e-10, volume_step: 1e-11 };
    expect(await evaluateExecutionPolicy(JSON.stringify({ operation: 'size_for_budget', spec: small, budget: 5e-11, per_lot: 1, allow_minimum: false })))
      .toEqual({ ok: false, error: 'minimum_lot_exceeds_budget' });
    expect(await evaluateExecutionPolicy(JSON.stringify({ operation: 'partial_close_volume', spec: small, volume: 1e-10, fraction: 0.5 })))
      .toEqual({ ok: true, result: { kind: 'partial_close_volume', volume: null } });
    const request = entry({ type: 'market', symbol: 'XAUUSD', side: 'buy', volume: 5e-11, sl: 1990, tp: 0 })
      .replace('"volume_min":0.01', '"volume_min":1e-10').replace('"volume_step":0.01', '"volume_step":1e-11');
    expect(await evaluateExecutionPolicy(request)).toEqual({ ok: false, error: 'invalid_broker_volume' });
  });

  it('rejects intermediate overflow, oversized inputs and malformed overrides without echoing them', async () => {
    const tiny = { ...spec, volume_min: 1e-308, volume_step: 1e-308, volume_max: 1e308 };
    for (const allow_minimum of [false, true]) {
      expect(await evaluateExecutionPolicy(JSON.stringify({ operation: 'size_for_budget', spec: tiny, budget: 1e308, per_lot: 1, allow_minimum })))
        .toEqual({ ok: false, error: 'non_finite_volume_calculation' });
    }
    expect(await evaluateExecutionPolicy('é'.repeat(600_000))).toEqual({ ok: false, error: 'input_too_large' });
    expect(await evaluateExecutionPolicy('{"operation":"dispatch","secret":"NEVER_ECHO"}')).toEqual({ ok: false, error: 'invalid_request' });
  });
});


describe('actual shared Rust receipt policy WASM',()=>{
  const payload = '{"ticket":9223372036854775807}';
  const request = (status:string,result_json:string|null=null,storedPayload=payload,account='account') => JSON.stringify({account:'account',payload,stored:{account,payload:storedPayload,status,result_json,error:null}});
  it('returns fresh without network or dispatch authority',async()=>{
    const fetch=vi.spyOn(globalThis,'fetch');
    try { expect(await evaluateReceiptStart(JSON.stringify({account:'account',payload,stored:null}))).toEqual({ok:true,decision:{kind:'fresh'}});expect(fetch).not.toHaveBeenCalled(); } finally {fetch.mockRestore();}
  });
  it('keeps exact Int64 replay bytes and checks original receipt identity first',async()=>{
    const result=await evaluateReceiptStart(request('succeeded','{"ok":true,"order":9223372036854775807}','{ "ticket": 9223372036854775807 }'));
    if(!result.ok || result.decision.kind!=='replay')throw Error('Missing replay');
    expect(result.decision.result_json).toContain('9223372036854775807');
    expect(await evaluateReceiptStart(request('succeeded',null,'{"ticket":9223372036854775806}'))).toEqual({ok:true,decision:{kind:'uncertain',reason:'mutation_id_payload_conflict'}});
    expect(await evaluateReceiptStart(request('succeeded',null,payload,'other'))).toEqual({ok:true,decision:{kind:'uncertain',reason:'mutation_account_mismatch'}});
  });
  it('preserves unresolved and corrupt reservations instead of starting again',async()=>{
    for(const status of ['dispatching','uncertain','broken'])expect(await evaluateReceiptStart(request(status))).toEqual({ok:true,decision:{kind:'uncertain',reason:status}});
    for(const status of ['succeeded','rejected'])for(const raw of [null,'not JSON','{}','{"ok":true,"order":9223372036854775808}']){
      const result=await evaluateReceiptStart(request(status,raw));
      if(!result.ok || result.decision.kind!=='replay')throw Error('Missing corrupt refusal');
      expect(JSON.parse(result.decision.result_json)).toMatchObject({ok:false,error:'broker_mutation_result_missing'});
    }
  });
  it('bounds UTF8 and rejects malformed or extra authority fields',async()=>{
    expect(await evaluateReceiptStart('é'.repeat(600000))).toEqual({ok:false,error:'input_too_large'});
    for(const raw of ['not JSON','{"account":"a","payload":"{}"}','{"account":"a","payload":"{}","stored":null,"authority":true}'])expect(await evaluateReceiptStart(raw)).toEqual({ok:false,error:'invalid_request'});
  });
});
