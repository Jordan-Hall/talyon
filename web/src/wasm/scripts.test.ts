// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll,expect,it,vi} from 'vitest';
import {loadExecutionPolicy} from './policy';
import {chartScriptForDisplay,runChartScriptInWorker} from './scripts';
beforeAll(async()=>{await loadExecutionPolicy(Uint8Array.from(await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm',import.meta.url))));});
const bars=[{time:1700000000,open:10,high:11,low:9,close:10,volume:1},{time:1700000900,open:12,high:13,low:11,close:12,volume:2}];
it('runs native scripts locally with plots, drawings and reviewed input bounds',async()=>{
  const fetch=vi.spyOn(globalThis,'fetch');try{const output=chartScriptForDisplay(await runChartScriptInWorker(JSON.stringify({source:'let p = input_int("Period", 2, 1, 20); plot(sma(close, p), "Average", color.blue); hline(10.0, "Support");',inputs:{Period:1},symbol:'XAUUSD',tf:'M15',bars})));
    expect(output.error).toBeNull();expect(output.plots[0]?.points).toEqual([[1700000000,10],[1700000900,12]]);expect(output.drawings[0]?.shape).toBe('hline');expect(output.inputs[0]).toMatchObject({name:'Period',kind:'int',value:1,min:1,max:20});expect(fetch).not.toHaveBeenCalled();
  }finally{fetch.mockRestore();}
});
it('preserves original Int64 times and refuses rounded rendering coordinates',async()=>{
  const raw=await runChartScriptInWorker(String.raw`{"source":"plot(close, \"Close\");","bars":[{"time":9007199254740993,"open":10,"high":11,"low":9,"close":10,"volume":1}]}`);expect(raw).toContain('9007199254740993');expect(()=>chartScriptForDisplay(raw)).toThrow('exact browser');
});
it('returns bounded native errors without retaining partial outputs or broker access',async()=>{
  for(const source of ['hline(10); while true {}','fetch("https://example.invalid");','eval("hline(10)");','for i in 0..201 { hline(10); }']){
    const output=chartScriptForDisplay(await runChartScriptInWorker(JSON.stringify({source,bars})));expect(output.error).not.toBeNull();expect(output.plots).toEqual([]);expect(output.drawings).toEqual([]);
  }
  expect(chartScriptForDisplay(await runChartScriptInWorker('{"source":"","broker":{}}')).error).not.toBeNull();
});

