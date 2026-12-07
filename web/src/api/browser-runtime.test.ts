// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {loadNativeCodec} from '../wasm/engines';
import type {NativePacket} from './native-socket';
import {afterEach,beforeAll,expect,it,vi} from 'vitest';
import {BrowserNativeReadRuntime,type NativeReadConnection} from './browser-runtime';
import {nativeReadSnapshot} from './native-snapshot';
import {nativeLiveBook} from './native-live-book';
import {nativeQuotePrices} from './native-quote-prices';
const emptyPrices=()=>nativeQuotePrices({schema_version:1,source:'native-catalog-and-quotes',freshness:'not-established',clock:'broker-reported-not-normalized',catalog_identities_count:0,quotes:[]},'');
import type {NativeAccount} from './native-session';
import {Hub} from './hub';
import {Trading,stateDecoder,statusDecoder,executionDecoder,jsonDecoder} from './trading';

afterEach(()=>{vi.restoreAllMocks();vi.unstubAllGlobals();vi.useRealTimers();});
function fixture(read:NativeReadConnection["read"]=async()=>{throw new Error("No fixture reply");}) {
  const baseline=nativeReadSnapshot({schema_version:1,source:'native_sync_baseline',completeness:'unknown',live_freshness:'not_established',
    account:{login:'18446744073709551615',profile_server:'Configured-Demo',profile_mode:'demo',read_only:false,balance:100,credit:0,blocked:0,leverage:100,trade_flags:0},
    sections:{account:'provided',terms:'absent',symbols:'unchanged',orders:'provided',positions:'absent',routing:'absent'},
    terms:null,server_timezone_minutes:null,symbols:[],orders:[],positions:[]},'');
  let connected=true;
  let account:NativeAccount={login:baseline.account.login,server:'Configured-Demo',mode:'demo',balance:100,credit:0,blocked:0,leverage:100,trade_flags:0,read_only:false};
  let emit:(packet?:NativePacket)=>void=()=>{};
  const detached=vi.fn();
  const close=vi.fn(async()=>{connected=false;});
  const connection:NativeReadConnection={get connected(){return connected;},get account(){return {...account};},
    get initialSnapshot(){return structuredClone(baseline);},get liveBook(){return nativeLiveBook({schema_version:1,source:'native_sync_and_pushes',completeness:'unknown',live_freshness:'not_established',symbols:[],orders:[],positions:[],observed_balance:null},'');},get quotePrices(){return emptyPrices();},subscribe(listener){emit=packet=>listener(packet??{command:55,sequence:1,flags:0,body:new Uint8Array()});return detached;},close,read};
  const owner=new AbortController();
  const runtime=new BrowserNativeReadRuntime(connection,owner.signal);
  return {runtime,owner,baseline,close,detached,emit:(packet?:NativePacket)=>emit(packet),replace:(change:Partial<typeof account>)=>{account={...account,...change};},drop:()=>{connected=false;}};
}
it('preserves exact u64 identity and section absence without claiming a complete book or demo authority',async()=>{
  const {runtime,baseline}=fixture();
  const state=runtime.readState();
  expect(state.baseline).toEqual(baseline);
  expect(state.account.login).toBe('18446744073709551615');
  expect(state.authority).toEqual({execution:'unavailable',serverIdentity:'configured-profile',bookCompleteness:'unknown',liveFreshness:'not_established'});
  state.baseline.account.balance=999;
  expect(runtime.readState().baseline.orders).toEqual([]);
  expect(runtime.readState().baseline.account.balance).toBe(100);
  expect(await runtime.request('/status',statusDecoder,'GET')).toEqual({connected:true,account_id:null,transport:'mt5-native'});
  expect(await runtime.request('/core/execution',executionDecoder,'GET')).toMatchObject({account:{paused:true}});
  await runtime.close();
});
it('refuses incomplete Core state and mutations through Trading without fetch, replay or Hub fallback',async()=>{
  const {runtime}=fixture();
  const fetch=vi.fn();vi.stubGlobal('fetch',fetch);
  const trading=new Trading(new Hub('tmt'),runtime);
  await expect(trading.core('/state',stateDecoder)).rejects.toThrow(/complete live account book/);
  for(const path of ['/order','/preview','/settings','/history','/bars']) {
    await expect(trading.core(path,jsonDecoder,'POST',{password:'SyntheticCredentialNeverSent'})).rejects.toThrow(/reads only/);
  }
  await expect(trading.core('/history',jsonDecoder)).rejects.toThrow(/unavailable/);
  expect(fetch).not.toHaveBeenCalled();await runtime.close();
});
it('separates current account balance from the unchanged synchronization baseline',async()=>{
  const {runtime,replace}=fixture();replace({balance:125});
  expect(runtime.readState().account.balance).toBe(125);
  expect(runtime.readState().baseline.account.balance).toBe(100);
  await runtime.close();
});
it('fences identity replacement and closes the owned session once on sign-in cancellation',async()=>{
  const {runtime,owner,replace,close}=fixture();replace({login:'1'});
  expect(()=>runtime.readState()).toThrow(/identity changed/);
  owner.abort();await runtime.close();expect(close).toHaveBeenCalledTimes(1);
  expect(await runtime.request('/status',statusDecoder,'GET')).toEqual({connected:false,account_id:null,transport:null});
  expect(()=>runtime.readState()).toThrow(/disconnected/);
});
it('terminates observations on owner shutdown and isolates subscriber cancellation',async()=>{
  const {runtime,owner,detached,emit}=fixture();
  const subscription=new AbortController();const receive=vi.fn();
  const observing=runtime.events(subscription.signal,receive);
  expect(receive.mock.calls[0]?.[0]).toBe('native-read-baseline');emit();expect(receive).toHaveBeenCalledTimes(2);
  subscription.abort();await observing;expect(detached).not.toHaveBeenCalled();
  expect(runtime.readState().account.login).toBe('18446744073709551615');
  const ended=runtime.events(new AbortController().signal,()=>{});const rejected=expect(ended).rejects.toThrow(/observation ended/);
  owner.abort();await rejected;await runtime.close();
});
it('ends observations after transport loss without using the stale baseline as a live state',async()=>{
  vi.useFakeTimers();const {runtime,drop}=fixture();
  const ended=runtime.events(new AbortController().signal,()=>{});const rejected=expect(ended).rejects.toThrow(/observation ended/);
  drop();await vi.advanceTimersByTimeAsync(1000);await rejected;
  expect(()=>runtime.readState()).toThrow(/disconnected/);await runtime.close();
});
it('refuses an ordinary browser connection before fetching modules or forwarding local credentials',async()=>{
  const fetch=vi.fn();vi.stubGlobal('fetch',fetch);
  await expect(BrowserNativeReadRuntime.connect({host:'broker.example.invalid',port:443,login:'1',password:'SyntheticCredentialNeverSent',
    profileJson:'{}',signal:new AbortController().signal})).rejects.toThrow(/Isolated Web App/);
  expect(fetch).not.toHaveBeenCalled();
});

beforeAll(async()=>{await loadNativeCodec(Uint8Array.from(await readFile(new URL('../wasm/generated/mt5_native/mt5_native_bg.wasm',import.meta.url))));});
it('records exact sparse raw quote observations in packet order without priced authority',async()=>{
  const {runtime,emit}=fixture();
  expect(runtime.readState().quotes.state).toBe('not-observed');
  const bytes=Uint8Array.from(Buffer.from('9bfe25fd1f40fc54d98f8e783f44e2fdfc8807','hex'));
  emit({command:51,sequence:1,flags:0,body:bytes});
  await vi.waitFor(()=>expect(runtime.readState().quotes.state).toBe('observed'));
  const state=runtime.readState();
  expect(state.quotes).toMatchObject({state:'observed',packet:{command:51,freshness:'not-established',observations:[{server_seconds:'1700000000',fields:[{bit:0,value:'123450'},{bit:3,value:'123460'},{bit:6,value:'123455'}]}]}});
  expect(state.authority.bookCompleteness).toBe('unknown');
  expect(state.quotes).not.toHaveProperty('bid');
  await runtime.close();
});
it('closes once on invalid quote bytes and drops pending decoding after owner cancellation',async()=>{
  const first=fixture();first.emit({command:51,sequence:1,flags:0,body:new Uint8Array([255])});
  await vi.waitFor(()=>expect(first.close).toHaveBeenCalledOnce());expect(first.detached).toHaveBeenCalledOnce();
  const second=fixture();second.emit({command:51,sequence:1,flags:0,body:Uint8Array.from(Buffer.from('9bfe25fd1f40fc54d98f8e783f44e2fdfc8807','hex'))});
  second.owner.abort();await second.runtime.close();await Promise.resolve();
  expect(()=>second.runtime.readState()).toThrow(/disconnected/);expect(second.close).toHaveBeenCalledOnce();
});

it('bounds pending raw observations and closes before an excessive queue can publish',async()=>{
  const {runtime,emit,close}=fixture();
  const bytes=Uint8Array.from(Buffer.from('9bfe25fd1f40fc54d98f8e783f44e2fdfc8807','hex'));
  for(let sequence=0;sequence<33;sequence++)emit({command:51,sequence,flags:0,body:bytes});
  await runtime.close();expect(close).toHaveBeenCalledOnce();expect(()=>runtime.readState()).toThrow(/disconnected/);
});
it('cleans up a synchronous subscription close before installing a monitor and handles subscription throws',async()=>{
  vi.useFakeTimers();
  const original=fixture();const snapshot=original.baseline;await original.runtime.close();
  for(const action of ['invalid','abort','throw']) {
    const owner=new AbortController();const detach=vi.fn();const close=vi.fn(async()=>{});
    const connection:NativeReadConnection={connected:true,account:{login:snapshot.account.login,server:'Configured-Demo',mode:'demo',balance:100,credit:0,blocked:0,leverage:100,trade_flags:0,read_only:false},initialSnapshot:snapshot,
      liveBook:nativeLiveBook({schema_version:1,source:'native_sync_and_pushes',completeness:'unknown',live_freshness:'not_established',symbols:[],orders:[],positions:[],observed_balance:null},''),quotePrices:emptyPrices(),
      subscribe(listener){
        if(action==='throw')throw new Error('Subscription failure');
        if(action==='abort')owner.abort();
        else listener({command:51,sequence:1,flags:0,body:new Uint8Array(65537)});
        return detach;
      },close,read:async()=>{throw new Error("No fixture reply");}};
    if(action==='throw')expect(()=>new BrowserNativeReadRuntime(connection,owner.signal)).toThrow(/observation could not start/);
    else {const runtime=new BrowserNativeReadRuntime(connection,owner.signal);await runtime.close();expect(detach).toHaveBeenCalledOnce();}
    expect(close).toHaveBeenCalledOnce();expect(vi.getTimerCount()).toBe(0);
  }
});

const historyBytes=Uint8Array.from(Buffer.from('09580000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001008100580000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000f0000000000000074000000020000000200000000020000000100000000000000000000000000000000000000000000000000000000000000d462f981388752bb19ab54b258dd0c','hex'));
it('performs one dated command102 read with actual WASM and keeps history outside Core authority',async()=>{
  const read=vi.fn(async(command:number,body?:Uint8Array)=>{expect(command).toBe(102);expect(body?.byteLength).toBe(69);return {command:102,sequence:1,flags:0,body:historyBytes};});
  const {runtime}=fixture(read);
  const result=await runtime.readHistory({symbol:'X',year:2026,month:9,day:16});
  expect(result).toMatchObject({accountLogin:'18446744073709551615',profileServer:'Configured-Demo',requestedDate:{year:2026,month:9,day:16},history:{symbol:'X',timeframe:'M1',closure:'not-established',freshness:'not-established',candles:[{server_seconds:'600',tick_volume:'9'},{server_seconds:'660',tick_volume:'11'}]}});
  expect(read).toHaveBeenCalledOnce();expect(runtime.readState()).not.toHaveProperty('history');await runtime.close();
});
it('refuses invalid dates before dispatch and closes on mismatched response symbols without replay',async()=>{
  const read=vi.fn(async()=>({command:102,sequence:1,flags:0,body:historyBytes}));const {runtime,close}=fixture(read);
  await expect(runtime.readHistory({symbol:'X',year:2026,month:2,day:30})).rejects.toThrow();expect(read).not.toHaveBeenCalled();
  await expect(runtime.readHistory({symbol:'OTHER',year:2026,month:9,day:16})).rejects.toThrow(/history read was refused/);expect(read).toHaveBeenCalledOnce();expect(close).toHaveBeenCalledOnce();
});
it('rejects parallel history reads and discards a delayed response after identity replacement',async()=>{
  let finish:(packet:NativePacket)=>void=()=>{};const read=vi.fn(()=>new Promise<NativePacket>(resolve=>{finish=resolve;}));const {runtime,replace,close}=fixture(read);
  const first=runtime.readHistory({symbol:'X',year:2026,month:9,day:16});const rejected=expect(first).rejects.toThrow(/history read was refused/);
  await vi.waitFor(()=>expect(read).toHaveBeenCalledOnce());await expect(runtime.readHistory({symbol:'X',year:2026,month:9,day:16})).rejects.toThrow(/already in progress/);
  replace({login:'2'});finish({command:102,sequence:1,flags:0,body:historyBytes});await rejected;expect(read).toHaveBeenCalledOnce();expect(close).toHaveBeenCalledOnce();
});
