// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll, expect, it, vi} from 'vitest';
import {loadExecutionPolicy} from './policy';
import {evaluateAdmissionCap, evaluateEntryPreflight} from './preflight';

const spec = {symbol:'XAUUSD', digits:2, point:0.01, tick_size:0.01, tick_value:1,
  volume_min:0.01, volume_step:0.01, volume_max:100, contract_size:100,
  stops_level_points:0, freeze_level_points:0};
const command = {type:'market',symbol:'XAUUSD',side:'buy',volume:0.01,sl:1990,tp:0};
const snapshot = {login:0,server:'Synthetic',currency:'USD',balance:100,equity:100,
  margin:0,margin_free:100,margin_level:0,positions:[],orders:[],specs:{XAUUSD:spec},
  quotes:{XAUUSD:{symbol:'XAUUSD',bid:2000,ask:2000.2,time_ms:1000}},timestamp_ms:1000};
const request = {command,id:'manual',declared_risk:null,snapshot,snapshot_age_ms:0,
  now_ms:1000,max_stale_ms:5000,max_quote_age_ms:60000,signal_daily_loss_pct:5,
  day_start_equity:100,forbid_hedging:true,allow_hedging:false,uncertain:[],one_click:false};
function raw(value:unknown):string {
  return JSON.stringify(value).replace('"login":0','"login":9223372036854775807');
}
beforeAll(async()=>{
  const bytes=await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm',import.meta.url));
  await loadExecutionPolicy(Uint8Array.from(bytes));
});
it('shares native protected risk and declared-risk floor without network authority',async()=>{
  const fetch=vi.spyOn(globalThis,'fetch');
  try {
    const result=await evaluateEntryPreflight(raw(request));
    if(!result.ok || result.decision.kind!=='entry') throw Error('Missing entry preflight');
    expect(result.decision.risk_cash).toBeCloseTo(10.2,12);
    expect(result.decision.unprotected).toBe(false);
    expect(await evaluateEntryPreflight(raw({...request,declared_risk:20}))).toEqual({ok:true,decision:{kind:'entry',risk_cash:20,unprotected:false}});
    expect(fetch).not.toHaveBeenCalled();
  } finally {fetch.mockRestore();}
});
it('preserves freshness, daily-loss and unresolved duplicate refusals',async()=>{
  expect(await evaluateEntryPreflight(raw({...request,snapshot_age_ms:5001}))).toEqual({ok:true,decision:{kind:'refused',refusal:{kind:'stale',reason:'5001'}}});
  expect(await evaluateEntryPreflight(raw({...request,now_ms:61001}))).toEqual({ok:true,decision:{kind:'refused',refusal:{kind:'stale_quote',reason:'60001'}}});
  const daily=await evaluateEntryPreflight(raw({...request,id:'bkt-signal',snapshot:{...snapshot,equity:95}}));
  expect(daily).toEqual({ok:true,decision:{kind:'refused',refusal:{kind:'invalid',reason:"daily loss limit: equity 95.00 is 5.0% below today's start 100.00; no new signal entries until tomorrow"}}});
  expect(await evaluateEntryPreflight(raw({...request,uncertain:[['previous','bad JSON']]}))).toEqual({ok:true,decision:{kind:'refused',refusal:{kind:'uncertain',reason:'previous'}}});
});
it('keeps protection policy and non-entry semantics separate from dispatch permission',async()=>{
  const unprotected=await evaluateEntryPreflight(raw({...request,command:{...command,sl:0}}));
  expect(unprotected).toEqual({ok:true,decision:{kind:'refused',refusal:{kind:'invalid',reason:'protective_stop_required_on_correct_side'}}});
  const cancel=raw({...request,command:{type:'cancel_order',ticket:0},snapshot:null,snapshot_age_ms:null}).replace('"ticket":0','"ticket":9223372036854775807');
  expect(await evaluateEntryPreflight(cancel)).toEqual({ok:true,decision:{kind:'non_entry'}});
});
it('preserves native minimum-lot exception conditions and overflow refusal',async()=>{
  const cap={strategies:[{enabled:true,id:'strategy',symbols:['XAUUSD'],timeframe:'M15',
    deterministic_small_account:{enabled:true,threshold_cash:750,currency:'USD'}}],
    snapshot,command,id:'st:strategy:XAUUSD:M15:1000',automatic:true,base_cap:5,committed:7,actual_risk:10.2};
  expect(await evaluateAdmissionCap(raw(cap))).toEqual({ok:true,cap_cash:17.2});
  for(const changed of [{...cap,automatic:false},{...cap,id:'manual'},
    {...cap,command:{...command,volume:0.02}},{...cap,snapshot:{...snapshot,currency:'GBP'}}]) {
    expect(await evaluateAdmissionCap(raw(changed))).toEqual({ok:true,cap_cash:5});
  }
  expect(await evaluateAdmissionCap(raw({...cap,committed:1.7e308,actual_risk:1.7e308}))).toEqual({ok:false,error:'admission_risk_overflow'});
});
it('rejects malformed envelopes and bounds original UTF8 JSON',async()=>{
  expect(await evaluateEntryPreflight(raw({...request,authority:true}))).toEqual({ok:false,error:'invalid_request'});
  expect(await evaluateAdmissionCap('{}')).toEqual({ok:false,error:'invalid_request'});
  expect(await evaluateEntryPreflight('é'.repeat(600000))).toEqual({ok:false,error:'input_too_large'});
});
