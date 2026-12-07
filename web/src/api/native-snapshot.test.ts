import { describe, expect, it } from 'vitest';
import { nativeReadSnapshot } from './native-snapshot';
const baseline = () => ({
  schema_version:1, source:'native_sync_baseline', completeness:'unknown', live_freshness:'not_established',
  account:{login:'18446744073709551615',profile_server:'Configured-Demo',profile_mode:'demo',read_only:false,balance:100,credit:0,blocked:-1,leverage:100,trade_flags:0},
  sections:{account:'provided',terms:'absent',symbols:'absent',orders:'absent',positions:'absent',routing:'absent'},
  terms:null, server_timezone_minutes:null, symbols:[], orders:[], positions:[],
});
describe('native synchronized baseline boundary', () => {
  it('preserves full broker login and explicitly unavailable metadata', () => {
    expect(nativeReadSnapshot(baseline(),'')).toEqual(baseline());
  });
  it('refuses absent nullable fields and fabricated live status', () => {
    for (const field of ['terms','server_timezone_minutes']) {
      const value:Record<string,unknown> = baseline(); delete value[field]; expect(()=>nativeReadSnapshot(value,'')).toThrow();
    }
    expect(()=>nativeReadSnapshot({...baseline(),live_freshness:'live'},'')).toThrow();
    expect(()=>nativeReadSnapshot({...baseline(),completeness:'complete'},'')).toThrow();
  });
  it('rejects rounded volume values and out-of-range signed record IDs', () => {
    const order = {ticket:'18446744073709551615',symbol:'XAUUSD',kind:2,state:0,time:'0',history_stamp:'0',time_done:'0',expiration:'0',price:2000,stop_limit:0,sl:0,tp:0,volume_units:'18446744073709551615',volume_lots:'184467440737.09551615',volume_initial_units:'1',volume_initial_lots:'0.00000001',magic:'-9223372036854775808',comment:''};
    expect(nativeReadSnapshot({...baseline(),sections:{...baseline().sections,orders:'provided'},orders:[order]},'').orders[0]).toEqual(order);
    for (const change of [{volume_lots:'184467440737.09552'},{volume_units:'01'},{volume_initial_lots:'0.000000010'},{magic:'-9223372036854775809'},{ticket:9007199254740992}]) {
      expect(()=>nativeReadSnapshot({...baseline(),sections:{...baseline().sections,orders:'provided'},orders:[{...order,...change}]},'')).toThrow();
    }
  });
  it('distinguishes absent, provided empty, and unchanged catalog sections', () => {
    const value=baseline();
    expect(nativeReadSnapshot(value,'').sections.orders).toBe('absent');
    expect(nativeReadSnapshot({...value,sections:{...value.sections,orders:'provided',positions:'provided',symbols:'unchanged'}},'').sections).toMatchObject({orders:'provided',positions:'provided',symbols:'unchanged'});
    expect(()=>nativeReadSnapshot({...value,sections:{...value.sections,terms:'provided'}},'')).toThrow();
    expect(()=>nativeReadSnapshot({...value,server_timezone_minutes:0},'')).toThrow();
    expect(()=>nativeReadSnapshot({...value,sections:{...value.sections,orders:'unchanged'}},'')).toThrow();
    expect(()=>nativeReadSnapshot({...value,sections:undefined},'')).toThrow();
  });
  it('rejects numeric, noncanonical and overflowing account IDs', () => {
    for (const login of [18446744073709551615,'01','0','-1','18446744073709551616']) {
      const value=baseline(); expect(()=>nativeReadSnapshot({...value,account:{...value.account,login}},'')).toThrow();
    }
  });
  it('refuses nonfinite ledger numbers and malformed profile metadata', () => {
    const value=baseline();
    for (const change of [{balance:NaN},{credit:Infinity},{blocked:-Infinity},{trade_flags:1.5},{profile_mode:'inferred-real'}]) {
      expect(()=>nativeReadSnapshot({...value,account:{...value.account,...change}},'')).toThrow();
    }
    expect(()=>nativeReadSnapshot({...value,server_timezone_minutes:841},'')).toThrow();
    expect(nativeReadSnapshot({...value,sections:{...value.sections,routing:'provided'},server_timezone_minutes:-840},'').server_timezone_minutes).toBe(-840);
  });
});
