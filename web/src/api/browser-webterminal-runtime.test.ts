// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {deflateSync} from 'node:zlib';
import {afterEach,beforeAll,expect,it,vi} from 'vitest';
import {loadWebTerminalCodec} from '../wasm/engines';
import {BrowserWebTerminalReadRuntime,type WebTerminalReadConnection} from './browser-webterminal-runtime';
import {Hub} from './hub';
import {Trading,jsonDecoder,stateDecoder,statusDecoder} from './trading';
import type {ReadFrame} from './webterminal-session';
import {WebTerminalQuoteDecoder} from './webterminal-quotes';

beforeAll(async()=>{
  const bytes=await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm',import.meta.url));
  await loadWebTerminalCodec(Uint8Array.from(bytes));
});
afterEach(()=>{vi.restoreAllMocks();vi.unstubAllGlobals();vi.useRealTimers();});
function accountBody(balance=125.5,equity=0,server='Observed-Demo'):Uint8Array<ArrayBuffer> {
  const body=new Uint8Array(744);const view=new DataView(body.buffer);
  view.setFloat64(9,balance,true);view.setFloat64(17,equity,true);
  for(const [offset,text] of [[25,'USD'],[355,server]] satisfies [number,string][]) {
    for(let index=0;index<text.length;index++)view.setUint16(offset+index*2,text.charCodeAt(index),true);
  }
  view.setInt32(739,10800,true);return body;
}
async function fixture() {
  let connected=true;
  let nextBody=accountBody();
  const close=vi.fn(()=>{connected=false;});
  const read=vi.fn(async(command:number)=>({command,code:0,body:nextBody.slice()}));
  let listener:(frame:ReadFrame)=>void=()=>{};const detached=vi.fn();
  const connection:WebTerminalReadConnection={get connected(){return connected;},read,close,subscribe(receive){listener=receive;return detached;}};
  const owner=new AbortController();
  const runtime=await BrowserWebTerminalReadRuntime.fromSession(connection,'18446744073709551615','Configured-Demo',owner.signal);
  return {runtime,owner,close,read,body:(body:Uint8Array)=>{nextBody=body.slice();},drop:()=>{connected=false;},emit:(frame:ReadFrame)=>listener(frame),detached};
}
it('uses real WASM account reads preserving u64 identity, zero equity and separate configured/reported server labels',async()=>{
  const {runtime,read}=await fixture();
  expect(read.mock.calls[0]?.[0]).toBe(3);
  const state=runtime.readState();
  expect(state.account).toMatchObject({login:'18446744073709551615',balance:125.5,reported_equity:0,configured_server:'Configured-Demo',observed_server:'Observed-Demo'});
  expect(state.authority).toEqual({execution:'unavailable',serverIdentity:'reported-unverified',bookCompleteness:'unknown',liveFreshness:'not_established'});
  state.account.balance=999;expect(runtime.readState().account.balance).toBe(125.5);
  runtime.close();
});
it('refuses Core state and trade operations without Hub fallback or credential forwarding',async()=>{
  const {runtime,read}=await fixture();const fetch=vi.fn();vi.stubGlobal('fetch',fetch);
  const trading=new Trading(new Hub('tmt'),runtime);
  await expect(trading.core('/state',stateDecoder)).rejects.toThrow(/complete live account book/);
  await expect(trading.core('/order',jsonDecoder,'POST',{password:'SyntheticCredentialNeverSent'})).rejects.toThrow(/reads only/);
  await expect(trading.core('/bars',jsonDecoder)).rejects.toThrow(/unavailable/);
  expect(fetch).not.toHaveBeenCalled();expect(read).toHaveBeenCalledTimes(1);runtime.close();
});
it('checks configured site origins before constructing a socket or sending credentials',async()=>{
  const fetch=vi.fn(async(_input:RequestInfo|URL)=>new Response(JSON.stringify({broker_websocket_origins:[]})));
  const socket=vi.fn();vi.stubGlobal('fetch',fetch);vi.stubGlobal('WebSocket',socket);
  const signal=new AbortController().signal;
  await expect(BrowserWebTerminalReadRuntime.connect({endpoint:'wss://broker.example.invalid/socket',login:'1',password:'SyntheticCredentialNeverSent',server:'Demo',signal})).rejects.toThrow(/not configured/);
  expect(fetch).toHaveBeenCalledTimes(1);expect(fetch.mock.calls[0]?.[0]).toBe('/v1/site');expect(socket).not.toHaveBeenCalled();
});
it('refreshes actual decoded account values without granting freshness or book authority',async()=>{
  const {runtime,body}=await fixture();body(accountBody(250,200));
  const state=await runtime.refreshAccount();expect(state.account.balance).toBe(250);expect(state.account.reported_equity).toBe(200);
  expect(state.account.freshness).toBe('not-established');expect(state.account.book_completeness).toBe('unknown');runtime.close();
});
it('closes the session on malformed or identity-changing refresh and sanitizes errors',async()=>{
  for(const invalid of [accountBody().subarray(0,743),accountBody(10,0,'Another-server')]) {
    const {runtime,body,close}=await fixture();body(invalid);
    await expect(runtime.refreshAccount()).rejects.toThrow('The local WebTerminal account refresh failed. Reconnect before reading it.');
    expect(close).toHaveBeenCalledOnce();expect(()=>runtime.readState()).toThrow(/disconnected/);
  }
});
it('ends account observations on owner cancellation and leaves subscription cancellation isolated',async()=>{
  const {runtime,owner,close,body}=await fixture();const signal=new AbortController();const receive=vi.fn();
  const ended=runtime.events(signal.signal,receive);body(accountBody(140));await runtime.refreshAccount();expect(receive).toHaveBeenCalledTimes(2);
  signal.abort();await ended;expect(runtime.readState().account.balance).toBe(140);
  const cancelled=runtime.events(new AbortController().signal,()=>{});const rejected=expect(cancelled).rejects.toThrow(/observation ended/);
  owner.abort();await rejected;expect(close).toHaveBeenCalledOnce();
  expect(await runtime.request('/status',statusDecoder,'GET')).toEqual({connected:false,account_id:null,transport:null});
});
it('terminates observation after broker socket loss',async()=>{
  vi.useFakeTimers();const {runtime,drop}=await fixture();
  const ended=runtime.events(new AbortController().signal,()=>{});const rejected=expect(ended).rejects.toThrow(/observation ended/);
  drop();await vi.advanceTimersByTimeAsync(1000);await rejected;expect(()=>runtime.readState()).toThrow(/disconnected/);runtime.close();
});
it('refuses a concurrent refresh without closing or duplicating the broker read',async()=>{
  const {runtime,read,close}=await fixture();
  let finish:(reply:Awaited<ReturnType<typeof read>>)=>void=()=>{};
  read.mockReturnValueOnce(new Promise(resolve=>{finish=resolve;}));
  const pending=runtime.refreshAccount();
  await expect(runtime.refreshAccount()).rejects.toThrow(/already in progress/);
  expect(read).toHaveBeenCalledTimes(2);expect(close).not.toHaveBeenCalled();
  finish({command:3,code:0,body:accountBody(170)});expect((await pending).account.balance).toBe(170);runtime.close();
});
it('discards a delayed account read after owner cancellation',async()=>{
  const {runtime,owner,read,close}=await fixture();
  let finish:(reply:Awaited<ReturnType<typeof read>>)=>void=()=>{};
  read.mockReturnValueOnce(new Promise(resolve=>{finish=resolve;}));
  const pending=runtime.refreshAccount();owner.abort();
  finish({command:3,code:0,body:accountBody(999)});
  await expect(pending).rejects.toMatchObject({name:'AbortError'});
  expect(close).toHaveBeenCalledOnce();expect(()=>runtime.readState()).toThrow(/disconnected/);
});
it('loads command4 once as a historical login snapshot and keeps account refresh separate',async()=>{
  const {runtime,read,body}=await fixture();
  expect(runtime.readState().loginBook).toEqual({state:'not-read'});
  read.mockImplementationOnce(async command=>({command,code:0,body:new Uint8Array(8)}));
  const initial=await runtime.readLoginBook();
  expect(initial).toMatchObject({login:'18446744073709551615',configured_server:'Configured-Demo',observed_server:'Observed-Demo',snapshot:{source:'login-snapshot',freshness:'not-established',positions:[],orders:[]}});
  expect(read.mock.calls.map(call=>call[0])).toEqual([3,4]);
  initial.snapshot.positions.length=999;
  expect((await runtime.readLoginBook()).snapshot.positions).toEqual([]);
  expect(read).toHaveBeenCalledTimes(2);
  body(accountBody(180));await runtime.refreshAccount();
  expect(read.mock.calls.map(call=>call[0])).toEqual([3,4,3]);
  expect(runtime.readState().loginBook).toMatchObject({state:'provided',snapshot:{source:'login-snapshot',freshness:'not-established'}});
  expect(runtime.readState().authority.bookCompleteness).toBe('unknown');runtime.close();
});
it('closes the owned session when the initial login snapshot is malformed',async()=>{
  const {runtime,read,close}=await fixture();
  read.mockImplementationOnce(async command=>({command,code:0,body:new Uint8Array(7)}));
  await expect(runtime.readLoginBook()).rejects.toThrow(/login snapshot was refused/);
  expect(close).toHaveBeenCalledOnce();expect(()=>runtime.readState()).toThrow(/disconnected/);
});
it('fences a pending login snapshot on owner cancellation and refuses concurrent re-reads',async()=>{
  const {runtime,owner,read,close}=await fixture();
  let finish:(reply:Awaited<ReturnType<typeof read>>)=>void=()=>{};
  read.mockReturnValueOnce(new Promise(resolve=>{finish=resolve;}));
  const pending=runtime.readLoginBook();
  await expect(runtime.readLoginBook()).rejects.toThrow(/already loading/);
  expect(read.mock.calls.map(call=>call[0])).toEqual([3,4]);expect(close).not.toHaveBeenCalled();
  owner.abort();finish({command:4,code:0,body:new Uint8Array(8)});
  await expect(pending).rejects.toMatchObject({name:'AbortError'});
  expect(close).toHaveBeenCalledOnce();expect(()=>runtime.readState()).toThrow(/disconnected/);
});
it('reads and retains a real WASM precision-only catalog without constructing full specs',async()=>{
  const {runtime,read}=await fixture();
  expect(runtime.readState().catalog).toEqual({state:'not-read'});
  const raw=new Uint8Array(530);const view=new DataView(raw.buffer);view.setUint32(0,1,true);view.setUint16(4,88,true);view.setUint32(196,3,true);view.setUint32(200,94,true);
  const body=Uint8Array.from([0,0,0,0,...deflateSync(raw)]);
  read.mockImplementationOnce(async command=>({command,code:0,body}));
  const catalog=await runtime.readSymbolCatalog();expect(catalog.symbols[0]).toMatchObject({name:'X',id:94,point:0.001,full_spec:false});
  catalog.symbols.length=0;
  expect((await runtime.readSymbolCatalog()).symbols).toHaveLength(1);
  expect(read.mock.calls.map(call=>call[0])).toEqual([3,34]);
  expect(runtime.readState().authority.execution).toBe('unavailable');runtime.close();
});
it('discards a pending catalog after the account owner cancels',async()=>{
  const {runtime,owner,read,close}=await fixture();
  let finish:(reply:Awaited<ReturnType<typeof read>>)=>void=()=>{};
  read.mockReturnValueOnce(new Promise(resolve=>{finish=resolve;}));
  const pending=runtime.readSymbolCatalog();
  await expect(runtime.readSymbolCatalog()).rejects.toThrow(/already loading/);
  owner.abort();finish({command:34,code:0,body:Uint8Array.from([0,0,0,0,...deflateSync(new Uint8Array(4))])});
  await expect(pending).rejects.toMatchObject({name:'AbortError'});expect(close).toHaveBeenCalledOnce();
});
it('observes actual WASM quote pushes only after capturing catalog precision without fabricating time or freshness',async()=>{
  const {runtime,read,emit}=await fixture();
  const push=new Uint8Array(50);const view=new DataView(push.buffer);view.setUint32(0,94,true);view.setFloat64(12,123000,true);view.setFloat64(20,124000,true);
  emit({command:8,code:0,body:push});expect(runtime.readState().quotes).toEqual({state:'not-observed'});
  const raw=new Uint8Array(530);const catalog=new DataView(raw.buffer);catalog.setUint32(0,1,true);catalog.setUint16(4,88,true);catalog.setUint32(196,3,true);catalog.setUint32(200,94,true);
  read.mockImplementationOnce(async command=>({command,code:0,body:Uint8Array.from([0,0,0,0,...deflateSync(raw)])}));await runtime.readSymbolCatalog();
  emit({command:8,code:0,body:push});expect(runtime.readState().quotes).toMatchObject({state:'observed',packet:{source:'quote-push',freshness:'not-established',quotes:[{price:{state:'quoted',bid:123,ask:124},server_time_ms:null}]}});
  const stats=new Uint8Array(274);const ticks=new DataView(stats.buffer);ticks.setUint32(0,94,true);ticks.setFloat64(20,123000,true);ticks.setFloat64(44,124000,true);ticks.setBigInt64(208,9223372036854775807n,true);
  emit({command:17,code:0,body:stats});expect(runtime.readState().quotes).toMatchObject({state:'observed',packet:{source:'tick-statistics',quotes:[{server_time_ms:'9223372036854775807'}]}});
  expect(runtime.readState().authority.execution).toBe('unavailable');runtime.close();
});
it('frees the owned quote decoder and detaches the session on malformed packets, once per lifetime',async()=>{
  const free=vi.spyOn(WebTerminalQuoteDecoder.prototype,'close');const {runtime,read,emit,close,detached}=await fixture();
  read.mockImplementationOnce(async command=>({command,code:0,body:Uint8Array.from([0,0,0,0,...deflateSync(new Uint8Array(4))])}));await runtime.readSymbolCatalog();
  emit({command:8,code:0,body:new Uint8Array(49)});runtime.close();
  expect(free).toHaveBeenCalledOnce();expect(detached).toHaveBeenCalledOnce();expect(close).toHaveBeenCalledOnce();expect(()=>runtime.readState()).toThrow(/disconnected/);
});
function historyRow():Uint8Array<ArrayBuffer>{const bytes=new Uint8Array(48);const view=new DataView(bytes.buffer);view.setInt32(0,10,true);for(const [offset,value] of [[4,100],[12,102],[20,99],[28,101]] satisfies [number,number][])view.setFloat64(offset,value,true);view.setBigInt64(36,9223372036854775807n,true);return bytes;}
function bookRemoval():Uint8Array<ArrayBuffer>{const bytes=new Uint8Array(368);const view=new DataView(bytes.buffer);view.setUint32(8,2,true);view.setBigUint64(12,18446744073709551615n,true);return bytes;}
function bookSeed():Uint8Array<ArrayBuffer>{const bytes=new Uint8Array(364);const view=new DataView(bytes.buffer);view.setUint32(4,1,true);view.setBigUint64(8,18446744073709551615n,true);view.setUint16(80,88,true);view.setUint32(156,2,true);return bytes;}
it('owns pre-seed command10 updates without resurrecting removed orders or claiming authority',async()=>{
  const {runtime,emit,body,read}=await fixture();
  emit({command:10,code:0,body:bookRemoval()});
  expect(runtime.readState().liveBook).toMatchObject({state:'awaiting-seed',queued_observations:1});
  body(bookSeed());const original=await runtime.readLoginBook();
  expect(original.snapshot.orders[0]?.ticket).toBe('18446744073709551615');
  expect(runtime.readState().liveBook).toMatchObject({state:'seeded',orders:[],completeness:'unknown',freshness:'not-established'});
  await runtime.readLoginBook();expect(read.mock.calls.map(([command])=>command)).toEqual([3,4]);
  expect(runtime.readState().authority.execution).toBe('unavailable');runtime.close();
});
it('closes the entire owned session and mirror once on malformed command10',async()=>{
  const module=await loadWebTerminalCodec();const free=vi.spyOn(module.WebTermLiveBook.prototype,'free');
  const {runtime,emit,close,detached}=await fixture();
  emit({command:10,code:0,body:new Uint8Array(11)});runtime.close();
  expect(close).toHaveBeenCalledOnce();expect(detached).toHaveBeenCalledOnce();expect(free).toHaveBeenCalledOnce();
  expect(()=>runtime.readState()).toThrow(/disconnected/);
});
it('cleans a synchronous malformed subscription push before allocating a monitor',async()=>{
  vi.useFakeTimers();let connected=true;const close=vi.fn(()=>{connected=false;});const detach=vi.fn();
  const connection:WebTerminalReadConnection={get connected(){return connected;},close,
    read:async command=>({command,code:0,body:accountBody()}),
    subscribe(receive){receive({command:10,code:0,body:new Uint8Array(11)});return detach;}};
  await expect(BrowserWebTerminalReadRuntime.fromSession(connection,'1','Configured-Demo',new AbortController().signal)).rejects.toThrow(/refused/);
  expect(close).toHaveBeenCalledOnce();expect(detach).toHaveBeenCalledOnce();expect(vi.getTimerCount()).toBe(0);
});
it('reads exactly one scoped local history command and preserves the caller server interval and raw volume',async()=>{
  const {runtime,body,read}=await fixture();body(historyRow());
  const result=await runtime.readHistory({symbol:'X',timeframe:'H4',fromServerSeconds:1,toServerSeconds:20});
  expect(read.mock.calls.map(([command])=>command)).toEqual([3,11]);
  expect(result).toMatchObject({login:'18446744073709551615',configured_server:'Configured-Demo',observed_server:'Observed-Demo',interval:{fromServerSeconds:1,toServerSeconds:20},history:{requested_symbol:'X',requested_timeframe:'H4',closure:'not-established',freshness:'not-established',candles:[{server_seconds:'10',volume_units:'9223372036854775807'}]}});
  expect(runtime.readState()).not.toHaveProperty('history');runtime.close();
});
it('refuses invalid intervals before dispatch and closes malformed candle responses without replay',async()=>{
  const {runtime,read,body,close}=await fixture();
  await expect(runtime.readHistory({symbol:'X',timeframe:'M1',fromServerSeconds:20,toServerSeconds:1})).rejects.toThrow();expect(read).toHaveBeenCalledTimes(1);
  body(new Uint8Array(47));await expect(runtime.readHistory({symbol:'X',timeframe:'M1',fromServerSeconds:1,toServerSeconds:20})).rejects.toThrow(/history read was refused/);expect(read).toHaveBeenCalledTimes(2);expect(close).toHaveBeenCalledOnce();
});
it('rejects concurrent history reads and drops the delayed packet after owner cancellation',async()=>{
  const {runtime,read,owner,close}=await fixture();let finish:(reply:Awaited<ReturnType<typeof read>>)=>void=()=>{};
  read.mockImplementationOnce(()=>new Promise<Awaited<ReturnType<typeof read>>>(resolve=>{finish=resolve;}));
  const pending=runtime.readHistory({symbol:'X',timeframe:'M1',fromServerSeconds:1,toServerSeconds:20});const rejected=expect(pending).rejects.toThrow(/cancelled/);
  await vi.waitFor(()=>expect(read).toHaveBeenCalledTimes(2));await expect(runtime.readHistory({symbol:'X',timeframe:'M1',fromServerSeconds:1,toServerSeconds:20})).rejects.toThrow(/already in progress/);
  owner.abort();finish({command:11,code:0,body:historyRow()});await rejected;expect(close).toHaveBeenCalledOnce();expect(read).toHaveBeenCalledTimes(2);
});


function specCatalog():Uint8Array<ArrayBuffer>{const raw=new Uint8Array(530);const view=new DataView(raw.buffer);view.setUint32(0,1,true);view.setUint16(4,88,true);view.setUint32(196,2,true);view.setUint32(200,7,true);return Uint8Array.from([0,0,0,0,...deflateSync(raw)]);}
function specPacket():Uint8Array<ArrayBuffer>{const raw=new Uint8Array(3072);const view=new DataView(raw.buffer);view.setUint32(0,1,true);view.setUint16(4,88,true);view.setUint32(1396,2,true);view.setUint32(1416,7,true);for(const [offset,value] of [[1400,0.01],[1444,2],[1452,0.01],[1460,100]] satisfies [number,number][])view.setFloat64(offset,value,true);view.setBigUint64(1876,1n,true);view.setBigUint64(1884,18446744073709551615n,true);view.setBigUint64(1892,1n,true);return raw;}
it('reads bound full specs once using captured immutable catalog and frees the actual WASM reader',async()=>{
  const module=await loadWebTerminalCodec();const free=vi.spyOn(module.WebTermSpecRead.prototype,'free');const {runtime,read,body}=await fixture();
  await expect(runtime.readSymbolSpecs(['X'])).rejects.toThrow(/catalog/);body(specCatalog());await runtime.readSymbolCatalog();body(specPacket());
  const names=['X'];const pending=runtime.readSymbolSpecs(names);names[0]='CHANGED';const value=await pending;
  expect(value.specs).toMatchObject({tick_value_context:'broker-reported',freshness:'not-established',symbols:[{name:'X',full_spec:true,max_volume_units:'18446744073709551615'}]});expect(read.mock.calls.map(([command])=>command)).toEqual([3,34,18]);expect(free).toHaveBeenCalledOnce();expect(runtime.readState().catalog).toMatchObject({state:'provided',value:{symbols:[{full_spec:false}]}});runtime.close();expect(free).toHaveBeenCalledOnce();
});
it('refuses unknown selection before dispatch and closes malformed specs without replay',async()=>{
  const {runtime,read,body,close}=await fixture();body(specCatalog());await runtime.readSymbolCatalog();await expect(runtime.readSymbolSpecs(['UNKNOWN'])).rejects.toThrow();expect(read).toHaveBeenCalledTimes(2);
  body(new Uint8Array(4));await expect(runtime.readSymbolSpecs(['X'])).rejects.toThrow(/specification read was refused/);expect(close).toHaveBeenCalledOnce();expect(read).toHaveBeenCalledTimes(3);
});
it('frees pending reader on owner cancellation and fences its late response',async()=>{
  const module=await loadWebTerminalCodec();const free=vi.spyOn(module.WebTermSpecRead.prototype,'free');const {runtime,read,body,owner}=await fixture();body(specCatalog());await runtime.readSymbolCatalog();let finish:(reply:Awaited<ReturnType<typeof read>>)=>void=()=>{};read.mockImplementationOnce(()=>new Promise<Awaited<ReturnType<typeof read>>>(resolve=>{finish=resolve;}));
  const pending=runtime.readSymbolSpecs(['X']);const rejected=expect(pending).rejects.toThrow(/cancelled/);await vi.waitFor(()=>expect(read).toHaveBeenCalledTimes(3));await expect(runtime.readSymbolSpecs(['X'])).rejects.toThrow(/already in progress/);owner.abort();expect(free).toHaveBeenCalledOnce();finish({command:18,code:0,body:specPacket()});await rejected;expect(free).toHaveBeenCalledOnce();
});

