import {afterEach,expect,it,vi} from 'vitest';
import {evaluateChartScript,SCRIPT_REQUEST_BYTES} from './scripts';
const output=JSON.stringify({plots:[],drawings:[],inputs:[],log:[],error:null,operations:0});
class ControlledWorker{
  static instances:ControlledWorker[]=[];
  onmessage:((event:MessageEvent)=>void)|null=null;onerror:(()=>void)|null=null;onmessageerror:(()=>void)|null=null;
  terminate=vi.fn();postMessage=vi.fn();constructor(readonly url?:unknown){ControlledWorker.instances.push(this);}
  complete(raw=output){this.onmessage?.(new MessageEvent('message',{data:{kind:'completed',output_json:raw}}));}
}
afterEach(()=>{ControlledWorker.instances=[];vi.unstubAllGlobals();vi.useRealTimers();});
function worker(index=0){const item=ControlledWorker.instances[index];if(!item)throw new Error('Missing worker');return item;}
it('passes the original Int64 JSON to a dedicated worker and terminates exactly once on completion',async()=>{
  vi.stubGlobal('Worker',ControlledWorker);const request='{"source":"plot(close);","bars":[{"time":9007199254740993}]}';const pending=evaluateChartScript(request);expect(worker().postMessage).toHaveBeenCalledWith({input_json:request});worker().complete();expect(await pending).toBe(output);expect(worker().terminate).toHaveBeenCalledTimes(1);
});
it('aborts and times out owned workers without replay or late publication',async()=>{
  vi.stubGlobal('Worker',ControlledWorker);vi.useFakeTimers();const owner=new AbortController();const pending=evaluateChartScript('{}',{signal:owner.signal});const late=worker().onmessage;owner.abort();await expect(pending).rejects.toThrow('cancelled');late?.(new MessageEvent('message',{data:{kind:'completed',output_json:output}}));expect(worker().terminate).toHaveBeenCalledTimes(1);
  const timed=evaluateChartScript('{}');const refusal=expect(timed).rejects.toThrow('time limit');await vi.advanceTimersByTimeAsync(5000);await refusal;expect(worker(1).terminate).toHaveBeenCalledTimes(1);
});
it('refuses excess jobs, malformed responses and oversized input without leaving workers alive',async()=>{
  vi.stubGlobal('Worker',ControlledWorker);const first=evaluateChartScript('{}'),second=evaluateChartScript('{}');await expect(evaluateChartScript('{}')).rejects.toThrow('already running');worker().complete('not JSON');await expect(first).rejects.toThrow('invalid data');worker(1).complete();await second;expect(worker().terminate).toHaveBeenCalledTimes(1);expect(()=>evaluateChartScript(' '.repeat(SCRIPT_REQUEST_BYTES+1))).toThrow('too large');expect(ControlledWorker.instances).toHaveLength(2);
});
it('closes on a worker failure and refuses an already cancelled job before creating a worker',async()=>{
  vi.stubGlobal('Worker',ControlledWorker);const pending=evaluateChartScript('{}');worker().onerror?.();await expect(pending).rejects.toThrow('unexpectedly');expect(worker().terminate).toHaveBeenCalledTimes(1);const owner=new AbortController();owner.abort();await expect(evaluateChartScript('{}',{signal:owner.signal})).rejects.toThrow('cancelled');expect(ControlledWorker.instances).toHaveLength(1);
});
it('uses one named Trusted Types policy that accepts only the bundled worker URL and preserves its trusted object',async()=>{
  vi.stubGlobal('Worker',ControlledWorker);
  const approved:object[]=[];
  const createPolicy=vi.fn((_name:string,rules:{createScriptURL:(value:unknown)=>string})=>({createScriptURL(value:unknown){const trusted={scriptURL:rules.createScriptURL(value)};approved.push(trusted);return trusted;}}));
  vi.stubGlobal('trustedTypes',{createPolicy});
  const first=evaluateChartScript('{}');expect(worker().url).toBe(approved[0]);expect(createPolicy.mock.calls[0]?.[0]).toBe('gold-desk-chart-script-worker');
  const rule=createPolicy.mock.calls[0]?.[1];expect(()=>rule?.createScriptURL('https://attacker.invalid/worker.js')).toThrow('untrusted');expect(()=>rule?.createScriptURL('blob:https://example.invalid/arbitrary')).toThrow('untrusted');
  worker().complete();await first;const second=evaluateChartScript('{}');worker(1).complete();await second;expect(createPolicy).toHaveBeenCalledTimes(1);
});
it('fails closed when the required named Trusted Types policy is denied',async()=>{
  vi.stubGlobal('Worker',ControlledWorker);vi.stubGlobal('trustedTypes',{createPolicy(){throw new TypeError('Policy denied');}});await expect(evaluateChartScript('{}')).rejects.toThrow('could not start');expect(ControlledWorker.instances).toHaveLength(0);
});
