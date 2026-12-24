// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll,expect,it,vi} from 'vitest';
import {loadExecutionPolicy} from './policy';
import {computeChartMarkup} from './markup';

beforeAll(async () => {await loadExecutionPolicy(Uint8Array.from(await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm',import.meta.url))));});
const bars = Array.from({length:120},(_,index) => {
  const price=100+Math.sin(index*Math.PI/10)*5+index*0.02;
  return {time:1700000000+index*300,open:price,high:price+0.2,low:price-0.2,close:price,volume:100};
});
const options = {symbol:'XAUUSD',timeframe:'M5',bars,
  spec:{symbol:'XAUUSD',digits:2,point:0.01,tick_size:0.01,tick_value:1,volume_min:0.01,volume_step:0.01,volume_max:100,contract_size:100,stops_level_points:0,freeze_level_points:0},
  config:{},ranker:{weights:[0.6,-1.2,1,1.5,0,0],bias:-1.5,samples:0}};
it('computes native swings, structure and annotations through actual WASM without network',async()=>{
  const fetcher=vi.spyOn(globalThis,'fetch');
  try {
    const result=await computeChartMarkup(options);
    expect(result).toMatchObject({symbol:'XAUUSD',timeframe:'M5'});
    expect(Array.isArray(result.swings) && result.swings.length > 4).toBe(true);
    expect(Array.isArray(result.levels) && result.levels.length > 0).toBe(true);
    expect(Array.isArray(result.sessions)).toBe(true);
    expect(result.fib).not.toBeNull();
    expect(fetcher).not.toHaveBeenCalled();
  } finally {fetcher.mockRestore();}
});
it('refuses incoherent candles, unordered timestamps and unbounded ranker data',async()=>{
  await expect(computeChartMarkup({...options,bars:[{...bars[0]!,high:-1}]})).rejects.toThrow();
  await expect(computeChartMarkup({...options,bars:[bars[1]!,bars[0]!]})).rejects.toThrow();
  await expect(computeChartMarkup({...options,ranker:{weights:[1],bias:0,samples:0}})).rejects.toThrow();
});
const day = 86400, monday = 1762732800; // Mon 10 Nov 2025 00:00 UTC
const daily = Array.from({length:30},(_,index) => {
  const price=100+index;
  return {time:monday-(29-index)*day,open:price,high:price+2,low:price-2,close:price+1,volume:10};
});
it('returns the previous day, week and month levels, and never the day still forming',async()=>{
  const result=await computeChartMarkup({...options,daily});
  const periods=result.periods as {period:string;current:boolean;high:number;low:number;mid:number}[];
  const previousDay=periods.find(p => p.period==='day' && !p.current)!;
  expect(periods.some(p => p.current)).toBe(false);
  expect(previousDay).toMatchObject({high:daily.at(-2)!.high,low:daily.at(-2)!.low,mid:(daily.at(-2)!.high+daily.at(-2)!.low)/2});
  expect(periods.some(p => p.period==='week' && !p.current)).toBe(true);
  expect(periods.some(p => p.period==='month')).toBe(true);
  expect((await computeChartMarkup(options)).periods).toEqual([]);
});
it('refuses daily candles gd-core would refuse',async()=>{
  await expect(computeChartMarkup({...options,daily:[daily[1]!,daily[0]!]})).rejects.toThrow('daily candles');
  await expect(computeChartMarkup({...options,daily:[{...daily[0]!,low:200}]})).rejects.toThrow('daily candles');
  await expect(computeChartMarkup({...options,daily:Array.from({length:401},(_,i) => ({...daily[0]!,time:i*day}))})).rejects.toThrow('daily candles');
});
